use super::{is_empty_attempt, parse_msg};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

const WORK_LIMIT: usize = 6000;

#[derive(Deserialize)]
struct Step {
    kind: String,
    text: Work,
}

#[derive(Deserialize)]
struct Subagent {
    id: String,
    title: Work,
    status: String,
    error: Option<Work>,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct ReportMessage {
    id: String,
    #[serde(default)]
    subagents: Vec<Subagent>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reports {
    messages: Vec<ReportMessage>,
    reports: Vec<(String, String)>,
    continues: Vec<String>,
    task_reports: Vec<(String, Vec<Work>)>,
}

fn push_json_string(out: &mut String, text: &str) {
    out.push_str(&serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string()));
}

fn push_json_units(out: &mut String, units: &[u16]) {
    out.push('"');
    for &unit in units {
        match unit {
            0x22 => out.push_str("\\\""),
            0x5c => out.push_str("\\\\"),
            0x08 => out.push_str("\\b"),
            0x0c => out.push_str("\\f"),
            0x0a => out.push_str("\\n"),
            0x0d => out.push_str("\\r"),
            0x09 => out.push_str("\\t"),
            0x20..=0x7e => out.push(char::from(unit as u8)),
            _ => {
                let _ = write!(out, "\\u{unit:04x}");
            }
        }
    }
    out.push('"');
}

fn push_json_string_array(out: &mut String, items: &[String]) {
    out.push('[');
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        push_json_string(out, item);
    }
    out.push(']');
}

fn report_groups(input: Reports) -> Value {
    let mut messages = HashMap::new();
    for message in input.messages {
        messages.entry(message.id).or_insert(message.subagents);
    }
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<Vec<u16>>> = HashMap::new();
    for (id, origin) in input.reports {
        let Some(agent) = messages
            .get(&format!("{origin}:subagents"))
            .and_then(|agents| agents.iter().find(|agent| agent.id == id))
        else {
            continue;
        };
        let text = agent
            .steps
            .iter()
            .rev()
            .find(|step| step.kind == "text")
            .map(|step| &step.text);
        let report = if agent.status == "completed" {
            text
        } else {
            agent.error.as_ref().or(text)
        };
        let mut line: Vec<_> = "Background subagent \"".encode_utf16().collect();
        line.extend(agent.title.units());
        line.extend(format!("\" {}", agent.status).encode_utf16());
        match report.map(Work::units) {
            Some(body) if !body.is_empty() => {
                line.extend(": ".encode_utf16());
                line.extend(body);
            }
            _ => line.push(u16::from(b'.')),
        }
        let lines = groups.entry(origin.clone()).or_insert_with(|| {
            order.push(origin);
            Vec::new()
        });
        lines.push(line);
    }
    let mut tasks: HashMap<_, _> = input.task_reports.into_iter().collect();
    for origin in input.continues {
        let extra = tasks.remove(&origin).unwrap_or_default();
        groups
            .entry(origin.clone())
            .or_insert_with(|| {
                order.push(origin);
                Vec::new()
            })
            .extend(extra.into_iter().map(|item| item.units()));
    }
    let mut out = String::from("{\"reports\":[");
    for (index, origin) in order.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let lines = groups.remove(origin).unwrap_or_default();
        out.push_str("{\"origin\":");
        push_json_string(&mut out, origin);
        out.push_str(",\"lines\":[");
        for (line_index, line) in lines.iter().enumerate() {
            if line_index > 0 {
                out.push(',');
            }
            push_json_units(&mut out, line);
        }
        out.push_str("]}");
    }
    out.push_str("]}");
    json!({"json": out})
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Work {
    Text(String),
    Units(Vec<u16>),
}

impl Work {
    fn units(&self) -> Vec<u16> {
        match self {
            Self::Text(text) => text.encode_utf16().collect(),
            Self::Units(units) => units.clone(),
        }
    }
}

fn append(work: &mut Vec<u16>, more: &[u16], separate_empty: bool) {
    if more.is_empty() {
        return;
    }
    if separate_empty || !work.is_empty() {
        work.extend([10, 10]);
    }
    work.extend_from_slice(more);
    if work.len() > WORK_LIMIT {
        work.drain(..work.len() - WORK_LIMIT);
    }
}

fn unique(ids: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Delivery {
    id: String,
    turn_id: Option<String>,
    sender_kind: String,
    channel: bool,
}

#[derive(Deserialize)]
struct Group {
    origin: String,
    turns: Vec<String>,
    lines: Vec<Work>,
    requests: Vec<Delivery>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Background {
    turn_id: String,
    groups: Vec<Group>,
}

struct Resume {
    index: usize,
    turn_id: String,
    previous: Vec<String>,
    work: Vec<u16>,
}

fn background(input: Background) -> Value {
    let mut positions = HashMap::new();
    let mut resumes: Vec<Resume> = Vec::new();
    let mut index = 0;
    for group in input.groups {
        let lines: Vec<_> = group.lines.iter().map(Work::units).collect();
        for delivery in group.requests {
            let current = index;
            index += 1;
            if delivery.channel || delivery.sender_kind == "routine" {
                continue;
            }
            let position = *positions.entry(delivery.id).or_insert_with(|| {
                resumes.push(Resume {
                    index: current,
                    turn_id: group.origin.clone(),
                    previous: vec![delivery.turn_id.unwrap_or_else(|| group.origin.clone())],
                    work: Vec::new(),
                });
                resumes.len() - 1
            });
            let resume = &mut resumes[position];
            resume.previous.extend(group.turns.iter().cloned());
            resume.previous.push(input.turn_id.clone());
            for line in &lines {
                append(&mut resume.work, line, false);
            }
        }
    }
    let mut out = String::from("{\"entries\":[");
    for (entry_index, resume) in resumes.iter().enumerate() {
        if entry_index > 0 {
            out.push(',');
        }
        out.push_str(&format!("{{\"index\":{},\"turnId\":", resume.index));
        push_json_string(&mut out, &resume.turn_id);
        out.push_str(",\"previousTurnIds\":");
        push_json_string_array(&mut out, &unique(resume.previous.iter().cloned()));
        out.push_str(",\"workSteps\":");
        push_json_units(&mut out, &resume.work);
        out.push('}');
    }
    out.push_str("]}");
    json!({"json": out})
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Continuation {
    turn_id: String,
    previous_turn_ids: Vec<String>,
    work_steps: Work,
    recap_sent: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Retry {
    delivery_id: Option<String>,
    previous: Option<Continuation>,
    finished: Option<Continuation>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Requeue {
    turn_id: String,
    resume: Option<Continuation>,
    append_steps: Work,
    deliveries: Vec<Retry>,
    messages: Vec<Value>,
    failure_reports: HashSet<String>,
}

fn requeue(input: Requeue) -> Result<Value, String> {
    let Requeue {
        turn_id,
        resume,
        append_steps,
        deliveries,
        messages,
        failure_reports,
    } = input;
    let mut remove = Vec::new();
    if resume.is_none() {
        for (index, row) in messages.iter().enumerate().rev() {
            let message = parse_msg(row)?;
            if is_empty_attempt(&message, &turn_id, message.item_type.as_deref())
                || row["id"]
                    .as_str()
                    .is_some_and(|id| failure_reports.contains(id))
            {
                remove.push(index);
            }
        }
    }
    let extra = append_steps.units();
    let mut out = String::from("{\"remove\":[");
    for (index, position) in remove.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(out, "{position}");
    }
    out.push_str("],\"entries\":[");
    for (index, delivery) in deliveries.into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let delivery_id = delivery.delivery_id.unwrap_or_default();
        let finished = delivery.finished.is_some();
        let Some(next) = delivery.finished.as_ref().or(resume.as_ref()) else {
            out.push_str("{\"deliveryId\":");
            push_json_string(&mut out, &delivery_id);
            out.push_str(",\"continuation\":null,\"finished\":false}");
            continue;
        };
        let earlier = delivery.previous.as_ref();
        let previous = unique(
            earlier
                .into_iter()
                .flat_map(|item| item.previous_turn_ids.iter())
                .chain(next.previous_turn_ids.iter())
                .cloned(),
        );
        let mut work = if finished {
            next.work_steps.units()
        } else {
            earlier
                .map(|item| item.work_steps.units())
                .unwrap_or_default()
        };
        if finished {
            append(&mut work, &extra, true);
        } else {
            append(&mut work, &next.work_steps.units(), false);
            if work.len() > WORK_LIMIT {
                work.drain(..work.len() - WORK_LIMIT);
            }
        }
        out.push_str("{\"deliveryId\":");
        push_json_string(&mut out, &delivery_id);
        out.push_str(",\"continuation\":{\"turnId\":");
        push_json_string(&mut out, &next.turn_id);
        out.push_str(",\"previousTurnIds\":");
        push_json_string_array(&mut out, &previous);
        out.push_str(",\"workSteps\":");
        push_json_units(&mut out, &work);
        if next.recap_sent == Some(true) {
            out.push_str(",\"recapSent\":true");
        }
        out.push_str("},\"finished\":");
        out.push_str(if finished { "true" } else { "false" });
        out.push('}');
    }
    out.push_str("]}");
    Ok(json!({"json": out}))
}

pub(super) fn run(request: Value) -> Result<Value, String> {
    let invalid = |_| "invalidRequest".to_string();
    match request["op"].as_str() {
        Some("recoveryReports") => Ok(report_groups(
            serde_json::from_value(request).map_err(invalid)?,
        )),
        Some("backgroundRecovery") => Ok(background(
            serde_json::from_value(request).map_err(invalid)?,
        )),
        Some("requeueRecovery") => requeue(serde_json::from_value(request).map_err(invalid)?),
        _ => Err("invalidRequest".to_string()),
    }
}
