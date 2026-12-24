use crate::base::*;
use crate::client::Client;
use crate::session::{Thread, Turn};
use serde_json::{Value, json};
use std::rc::Rc;

const STEP_LIMIT: usize = 40;
const STREAM_LIMIT: usize = 2000;
const LAUNCH_LIMIT: usize = 24;
const BACKGROUND_MS: f64 = 1_800_000.0;
const MAX_WORK_MS: f64 = 14_400_000.0;

pub fn empty_state() -> Value {
    json!({ "turns": [], "turnOf": [], "aliases": [], "streams": [] })
}

fn iso(ms: f64) -> String {
    let days = (ms / 86_400_000.0).floor();
    let left = (ms - days * 86_400_000.0) as i64;
    let shifted = days as i64 + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let (hour, minute, second) = (left / 3_600_000, left / 60_000 % 60, left / 1000 % 60);
    format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{:03}Z",
        left % 1000
    )
}

fn iso_ms(text: &str) -> Option<f64> {
    let part = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let year_of_era = shifted.rem_euclid(400);
    let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let days = era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100
        + day_of_year
        - 719_468;
    let seconds = days * 86_400 + part(11, 13)? * 3600 + part(14, 16)? * 60 + part(17, 19)?;
    Some((seconds * 1000 + part(20, 23).unwrap_or(0)) as f64)
}

fn first_text(input: Option<&Value>, keys: &[&str]) -> Option<String> {
    let found = keys
        .iter()
        .filter_map(|key| input.and_then(|input| text_of(input, key)))
        .find(|text| !js_trim(text).is_empty());
    found.map(str::to_owned)
}

fn joined_text(content: &Value) -> String {
    let texts = content
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| text_of(part.get("content")?, "text"));
    texts
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn result_text(output: &Value, content: &Value) -> String {
    if let Some(text) = output.as_str() {
        return text.to_owned();
    }
    first_text(
        Some(output),
        &["output", "result", "text", "error", "message"],
    )
    .unwrap_or_else(|| joined_text(content))
}

fn title_of(tools: &[String], name: &str) -> Option<String> {
    tools.iter().find_map(|tool| {
        if name == tool {
            return Some(String::new());
        }
        name.strip_prefix(tool.as_str())
            .and_then(|rest| rest.strip_prefix(": "))
            .map(|rest| js_trim(rest).to_owned())
    })
}

fn step_kind(kind: Option<&str>) -> &'static str {
    match kind {
        Some("read") => "read",
        Some("search") => "search",
        Some("edit" | "delete" | "move") => "edit",
        Some("execute") => "command",
        Some("fetch") => "web",
        Some("think") => "thinking",
        _ => "tool",
    }
}

impl Client {
    fn fold(&self, op: &str, input: Value) -> Value {
        let request = merged(
            json!({ "op": op, "state": *self.subagents.borrow(), "now": iso(now_ms()), "stepLimit": STEP_LIMIT }),
            input,
        );
        let answer = openbot_subagent_updates::run(request).unwrap_or(Value::Null);
        let read = |name: &str| {
            text_of(&answer, name)
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .unwrap_or(Value::Null)
        };
        let state = read("state");
        if state.is_object() {
            *self.subagents.borrow_mut() = state;
        }
        let launches = read("launches");
        if launches.is_array() {
            *self.launches.borrow_mut() = launches;
        }
        read(if op == "stopSubagents" {
            "changes"
        } else {
            "change"
        })
    }
    fn holds_subagent_turn(&self, turn: &str) -> bool {
        self.subagents.borrow()["turns"]
            .as_array()
            .is_some_and(|turns| turns.iter().any(|entry| entry[0] == turn))
    }
    fn show_subagents(&self, change: &Value) {
        let Some(turn) = text_of(change, "turnId") else {
            return;
        };
        let thread = self.subagent_threads.borrow().get(turn).cloned();
        if !self.holds_subagent_turn(turn) {
            self.subagent_threads.borrow_mut().shift_remove(turn);
        }
        if let Some(thread) = thread {
            self.notify(
                "turn/subagents/updated",
                json!({ "threadId": thread, "turnId": turn, "subagents": change["subagents"] }),
            );
        }
    }
    fn own_subagents(&self, turn: &Turn, thread: &Thread) {
        self.subagent_threads
            .borrow_mut()
            .insert(turn.id.clone(), thread.id.clone());
    }
    pub fn end_subagent_turn(&self, turn: &str) {
        let change = self.fold("endSubagentTurn", json!({ "turnId": turn }));
        self.show_subagents(&change);
        if !self.holds_subagent_turn(turn) {
            self.subagent_threads.borrow_mut().shift_remove(turn);
        }
    }
    fn stop_subagents(&self, turns: Option<&[String]>) {
        let changes = self.fold("stopSubagents", json!({ "turnIds": turns }));
        for change in changes.as_array().into_iter().flatten() {
            self.show_subagents(change);
        }
    }
    pub fn stop_all_subagents(&self) {
        self.stop_subagents(None);
        *self.launches.borrow_mut() = json!([]);
    }
    pub fn stop_subagents_of(&self, thread: &str) {
        let turns: Vec<String> = self
            .subagent_threads
            .borrow()
            .iter()
            .filter(|(_, owner)| *owner == thread)
            .map(|(turn, _)| turn.clone())
            .collect();
        if turns.is_empty() {
            return;
        }
        self.stop_subagents(Some(&turns));
        for turn in turns {
            if !self.holds_subagent_turn(&turn) {
                self.subagent_threads.borrow_mut().shift_remove(&turn);
            }
        }
    }
    fn running_subagents(&self, thread: &Thread) -> Vec<f64> {
        let state = self.subagents.borrow();
        let owners = self.subagent_threads.borrow();
        let turns = state["turns"].as_array().into_iter().flatten();
        turns
            .filter(|entry| {
                entry[0]
                    .as_str()
                    .and_then(|turn| owners.get(turn))
                    .is_some_and(|owner| *owner == thread.id)
            })
            .flat_map(|entry| array_of(&entry[1], "subagents"))
            .filter(|subagent| flag_of(subagent, "background") && subagent["status"] == "running")
            .map(|subagent| {
                text_of(&subagent, "startedAt")
                    .and_then(iso_ms)
                    .unwrap_or(f64::NEG_INFINITY)
            })
            .collect()
    }
    pub fn runs_subagents(&self, thread: &Thread) -> bool {
        !self.running_subagents(thread).is_empty()
    }
    pub fn subagents_until(&self, thread: &Thread) -> f64 {
        self.running_subagents(thread)
            .into_iter()
            .map(|started| started + MAX_WORK_MS)
            .fold(0.0, f64::max)
    }
    pub fn works_until(&self, thread: &Thread) -> Value {
        if thread.work_hold.borrow().is_some() {
            return json!("held");
        }
        let background = thread
            .background_until
            .get()
            .min(thread.background_since.get() + MAX_WORK_MS);
        json!(background.max(self.subagents_until(thread)))
    }
    pub fn fold_subagent_tool(self: &Rc<Self>, thread: &Rc<Thread>, turn: &Rc<Turn>, step: &Value) {
        let (Some(id), item) = (text_of(step, "toolCallId"), &step["item"]) else {
            return;
        };
        if !item.is_object() {
            return;
        }
        let status = text_of(item, "status");
        let input = item.get("arguments").filter(|input| input.is_object());
        let tools: Vec<String> = self
            .trait_of("subagentTools")
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        if !tools.is_empty() {
            let title = title_of(&tools, text_of(item, "name").unwrap_or(""));
            let ended = matches!(status, Some("completed" | "failed"));
            let written = serde_json::from_str::<Value>(&joined_text(&step["content"]))
                .ok()
                .filter(|input| input.is_object() && !ended);
            let input = input.or(written.as_ref());
            let shown = title.clone().filter(|title| !title.is_empty());
            let description = shown
                .or_else(|| first_text(input, &["description", "title"]))
                .unwrap_or_default();
            self.own_subagents(turn, thread);
            let change = self.fold(
                "foldAcpTool",
                json!({
                    "turnId": turn.id,
                    "callId": id,
                    "title": title,
                    "ended": ended,
                    "input": input,
                    "description": description,
                    "prompt": first_text(input, &["prompt", "task", "goal"]),
                    "agentType": first_text(input, &["subagent_type", "agent", "role"]),
                    "status": status,
                    "resultText": result_text(&item["result"], &step["content"]),
                }),
            );
            self.show_subagents(&change);
        }
        if !self.has("childSessionUpdates") {
            return;
        }
        self.note_launch(id, input);
        if status == Some("completed") {
            let metadata = &item["result"]["metadata"];
            let input =
                json!({ "metadataStatus": metadata["status"], "sessionId": metadata["sessionID"] });
            let change = self.fold("markOpenCodeBackground", input);
            self.show_subagents(&change);
        }
    }
    fn note_launch(&self, id: &str, input: Option<&Value>) {
        let (Some(title), Some(prompt)) = (
            first_text(input, &["description"]),
            first_text(input, &["prompt"]),
        ) else {
            return;
        };
        if input.is_some_and(|input| input["sessionID"].is_string()) {
            return;
        }
        let launch = json!({
            "title": title,
            "prompt": prompt,
            "agentType": first_text(input, &["agent", "subagent_type"]),
            "background": input.is_some_and(|input| flag_of(input, "background")),
        });
        let mut launches = self.launches.borrow_mut();
        let Some(held) = launches.as_array_mut() else {
            return;
        };
        match held.iter_mut().find(|entry| entry[0] == id) {
            Some(entry) => entry[1] = launch,
            None => held.push(json!([id, launch])),
        }
        let extra = held.len().saturating_sub(LAUNCH_LIMIT);
        held.drain(..extra);
    }
    pub fn fold_child_update(self: &Rc<Self>, params: &Value) {
        let thread = text_of(params, "rootSessionId").and_then(|id| self.thread(id));
        let turn = thread.as_ref().and_then(|thread| thread.turn());
        if let (Some(thread), Some(turn)) = (&thread, &turn) {
            turn.last_activity.set(now_ms());
            self.own_subagents(turn, thread);
        }
        if let Some(thread) = thread.filter(|thread| thread.background_until.get() > 0.0) {
            thread
                .background_until
                .set(thread.background_until.get().max(now_ms() + BACKGROUND_MS));
        }
        let update = params.get("update").filter(|update| update.is_object());
        let input = json!({
            "launches": *self.launches.borrow(),
            "turnId": turn.map(|turn| turn.id.clone()),
            "params": params,
            "streamLimit": STREAM_LIMIT,
            "acpKind": update.map_or("", |update| step_kind(text_of(update, "kind"))),
        });
        let change = self.fold("foldOpenCodeChild", input);
        self.show_subagents(&change);
        self.publish();
    }
}
