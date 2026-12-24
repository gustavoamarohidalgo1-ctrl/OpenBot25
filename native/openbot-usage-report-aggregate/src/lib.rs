use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

#[derive(Default, Clone)]
struct Bucket {
    values: Map<String, Value>,
    sessions: Vec<String>,
    turns: Vec<String>,
    usage_turns: Vec<String>,
}

impl Bucket {
    fn add_unique(list: &mut Vec<String>, item: String) {
        if !list.contains(&item) {
            list.push(item);
        }
    }
    fn add_usage_turn(&mut self, turn: &str) {
        Self::add_unique(&mut self.usage_turns, turn.to_string());
    }
    fn add_session(&mut self, session: &str) {
        Self::add_unique(&mut self.sessions, session.to_string());
    }
    fn add_turn(&mut self, turn: &str) {
        Self::add_unique(&mut self.turns, turn.to_string());
    }
    fn bump(&mut self, key: &str, amount: f64) {
        let current = self.values.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        self.values.insert(key.to_string(), Value::from(current + amount));
    }
}

fn token_keys() -> [&'static str; 4] {
    ["uncachedInput", "cachedInput", "cacheCreation", "output"]
}

fn empty_values() -> Map<String, Value> {
    let mut values = Map::new();
    for key in ["uncachedInput", "cachedInput", "cacheCreation", "output"] {
        values.insert(key.to_string(), Value::Null);
    }
    values.insert("processedTokens".to_string(), Value::from(0));
    values.insert("estimatedCostUsd".to_string(), Value::Null);
    values.insert("incompleteRecords".to_string(), Value::from(0));
    values.insert("unpricedRecords".to_string(), Value::from(0));
    values.insert("userMessages".to_string(), Value::from(0));
    values.insert("assistantMessages".to_string(), Value::from(0));
    values
}

fn bucket_value(bucket: &Bucket) -> Value {
    let mut out = bucket.values.clone();
    out.insert("sessions".to_string(), Value::from(bucket.sessions.len() as i64));
    out.insert("turns".to_string(), Value::from(bucket.turns.len() as i64));
    let missing = bucket
        .turns
        .iter()
        .filter(|turn| !bucket.usage_turns.contains(turn))
        .count();
    out.insert("missingUsageTurns".to_string(), Value::from(missing as i64));
    Value::Object(out)
}

fn aggregate(input: &Map<String, Value>) -> Result<Value, String> {
    let dates: Vec<String> = input
        .get("dates")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let collection_started = input.get("collectionStartedAt").and_then(Value::as_str).unwrap_or("");
    let mut totals = Bucket {
        values: empty_values(),
        sessions: Vec::new(),
        turns: Vec::new(),
        usage_turns: Vec::new(),
    };
    let mut day_buckets: Vec<(String, Bucket)> = dates
        .iter()
        .map(|date| {
            (
                date.clone(),
                Bucket {
                    values: empty_values(),
                    sessions: Vec::new(),
                    turns: Vec::new(),
                    usage_turns: Vec::new(),
                },
            )
        })
        .collect();
    let mut models: Vec<(String, String, Bucket)> = Vec::new();
    let mut agents: Vec<(String, Bucket)> = Vec::new();
    let mut provider_days: Vec<Map<String, Value>> = Vec::new();
    let mut updated_at: Option<String> = None;
    let records = input
        .get("records")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let activity = input
        .get("activity")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let skills_input = input
        .get("skills")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;

    let targets_for = |row: &Map<String, Value>,
                            totals: &mut Bucket,
                            day_buckets: &mut Vec<(String, Bucket)>,
                            models: &mut Vec<(String, String, Bucket)>,
                            agents: &mut Vec<(String, Bucket)>,
                            provider_days: &mut Vec<Map<String, Value>>,
                            updated_at: &mut Option<String>|
     -> Result<(Vec<usize>, Option<usize>), String> {
        let date = row
            .get("date")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let Some(day_index) = day_buckets.iter().position(|(entry, _)| entry == date) else {
            return Ok((Vec::new(), None));
        };
        let recorded = row
            .get("recordedAt")
            .and_then(Value::as_str)
            .unwrap_or(date);
        if updated_at.as_deref().is_none_or(|current| recorded > current) {
            *updated_at = Some(recorded.to_string());
        }
        let provider = row
            .get("provider")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        let model = row
            .get("model")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        let model_index = match models.iter().position(|(p, m, _)| *p == provider && *m == model) {
            Some(index) => index,
            None => {
                models.push((
                    provider.clone(),
                    model.clone(),
                    Bucket {
                        values: empty_values(),
                        sessions: Vec::new(),
                        turns: Vec::new(),
                        usage_turns: Vec::new(),
                    },
                ));
                models.len() - 1
            }
        };
        let agent_id = row
            .get("agentId")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        let agent_index = match agents.iter().position(|(id, _)| *id == agent_id) {
            Some(index) => index,
            None => {
                agents.push((
                    agent_id.clone(),
                    Bucket {
                        values: empty_values(),
                        sessions: Vec::new(),
                        turns: Vec::new(),
                        usage_turns: Vec::new(),
                    },
                ));
                agents.len() - 1
            }
        };
        let cell_index = provider_days.iter().position(|cell| {
            cell.get("date").and_then(Value::as_str) == Some(date)
                && cell.get("provider").and_then(Value::as_str) == Some(provider.as_str())
        });
        let cell_index = match cell_index {
            Some(index) => Some(index),
            None => {
                let mut cell = Map::new();
                cell.insert("date".to_string(), Value::String(date.to_string()));
                cell.insert("provider".to_string(), Value::String(provider.clone()));
                cell.insert("processedTokens".to_string(), Value::from(0));
                cell.insert("cachedInput".to_string(), Value::Null);
                cell.insert("estimatedCostUsd".to_string(), Value::Null);
                provider_days.push(cell);
                Some(provider_days.len() - 1)
            }
        };
        let _ = (totals, day_buckets);
        Ok((vec![usize::MAX - 2, day_index, model_index, agent_index], cell_index))
    };


    for row in records {
        let Some(record) = row.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let indexes = targets_for(record, &mut totals, &mut day_buckets, &mut models, &mut agents, &mut provider_days, &mut updated_at)?;
        let (targets, cell_index) = indexes;
        if targets.is_empty() {
            continue;
        }
        let tokens = record
            .get("tokens")
            .and_then(Value::as_object)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let token_value = |key: &str| tokens.get(key).and_then(Value::as_f64);
        let turn_key = record
            .get("turnKey")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let session_key = record
            .get("sessionKey")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let cost = record.get("cost").and_then(Value::as_f64);
        let reported = token_keys().iter().any(|key| token_value(key).is_some());
        let incomplete = token_keys().iter().any(|key| token_value(key).is_none());
        let apply = |bucket: &mut Bucket| {
            if reported {
                bucket.add_usage_turn(&turn_key);
            }
            bucket.add_session(&session_key);
            for key in token_keys() {
                if let Some(amount) = token_value(key) {
                    bucket.bump(key, amount);
                    bucket.bump("processedTokens", amount);
                }
            }
            if incomplete {
                bucket.bump("incompleteRecords", 1.0);
            }
            match cost {
                Some(value) => {
                    let current = bucket
                        .values
                        .get("estimatedCostUsd")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    bucket
                        .values
                        .insert("estimatedCostUsd".to_string(), Value::from(current + value));
                }
                None => {
                    bucket.bump("unpricedRecords", 1.0);
                }
            }
        };
        apply(&mut totals);
        apply(&mut day_buckets[targets[1]].1);
        apply(&mut models[targets[2]].2);
        apply(&mut agents[targets[3]].1);
        if let Some(cell_position) = cell_index {
            let cell = &mut provider_days[cell_position];
            let mut processed = cell
                .get("processedTokens")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            for key in token_keys() {
                if let Some(amount) = token_value(key) {
                    processed += amount;
                }
            }
            cell.insert("processedTokens".to_string(), Value::from(processed));
            if let Some(cached) = token_value("cachedInput") {
                let current = cell.get("cachedInput").and_then(Value::as_f64).unwrap_or(0.0);
                cell.insert("cachedInput".to_string(), Value::from(current + cached));
            }
            if let Some(value) = cost {
                let current = cell
                    .get("estimatedCostUsd")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                cell.insert("estimatedCostUsd".to_string(), Value::from(current + value));
            }
        }
    }
    for row in activity {
        let Some(record) = row.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let indexes = targets_for(record, &mut totals, &mut day_buckets, &mut models, &mut agents, &mut provider_days, &mut updated_at)?;
        let (targets, _) = indexes;
        if targets.is_empty() {
            continue;
        }
        let kind = record.get("kind").and_then(Value::as_str).unwrap_or("");
        let turn_key = record
            .get("turnKey")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let session_key = record
            .get("sessionKey")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let apply_activity = |bucket: &mut Bucket| {
            if kind == "turn" {
                bucket.add_turn(&turn_key);
                bucket.add_session(&session_key);
            } else if kind == "user" {
                bucket.bump("userMessages", 1.0);
            } else {
                bucket.bump("assistantMessages", 1.0);
            }
        };
        apply_activity(&mut totals);
        apply_activity(&mut day_buckets[targets[1]].1);
        apply_activity(&mut models[targets[2]].2);
        apply_activity(&mut agents[targets[3]].1);
    }

    let summary = bucket_value(&totals);
    let summary_processed = summary
        .get("processedTokens")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let mut skill_groups: Vec<(String, Map<String, Value>, Vec<String>)> = Vec::new();
    let mut skill_tokens_total = 0.0f64;
    for row in skills_input {
        let Some(record) = row.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let date = record.get("date").and_then(Value::as_str).unwrap_or("");
        if !day_buckets.iter().any(|(entry, _)| entry == date) {
            continue;
        }
        let name = record
            .get("skill")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        let position = match skill_groups.iter().position(|(entry_name, _, _)| entry_name == &name) {
            Some(index) => index,
            None => {
                let mut skill_row = Map::new();
                skill_row.insert("skill".to_string(), Value::String(name.clone()));
                skill_row.insert("loads".to_string(), Value::from(0));
                skill_row.insert("tokens".to_string(), Value::from(0));
                skill_row.insert("estimatedCostUsd".to_string(), Value::Null);
                skill_row.insert("agents".to_string(), Value::from(0));
                skill_row.insert("share".to_string(), Value::from(0.0));
                skill_groups.push((name.clone(), skill_row, Vec::new()));
                skill_groups.len() - 1
            }
        };
        let load_tokens = record.get("tokens").and_then(Value::as_f64);
        {
            let entry = &mut skill_groups[position].1;
            let loads = entry.get("loads").and_then(Value::as_f64).unwrap_or(0.0);
            entry.insert("loads".to_string(), Value::from(loads + 1.0));
            let tokens = load_tokens.unwrap_or(0.0);
            let current = entry.get("tokens").and_then(Value::as_f64).unwrap_or(0.0);
            entry.insert("tokens".to_string(), Value::from(current + tokens));
            skill_tokens_total += tokens;
            if let Some(cost) = record.get("cost").and_then(Value::as_f64) {
                let current_cost = entry
                    .get("estimatedCostUsd")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                entry.insert("estimatedCostUsd".to_string(), Value::from(current_cost + cost));
            }
        }
        let agent_id = record
            .get("agentId")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        if !skill_groups[position].2.contains(&agent_id) {
            skill_groups[position].2.push(agent_id);
        }
    }
    let mut skills_out: Vec<Value> = Vec::new();
    for (_, mut skill_row, loaded_by) in skill_groups {
        skill_row.insert("agents".to_string(), Value::from(loaded_by.len() as i64));
        let tokens = skill_row.get("tokens").and_then(Value::as_f64).unwrap_or(0.0);
        skill_row.insert(
            "share".to_string(),
            Value::from(if skill_tokens_total > 0.0 { tokens / skill_tokens_total } else { 0.0 }),
        );
        skills_out.push(Value::Object(skill_row));
    }
    skills_out.sort_by(|left, right| {
        let tokens_of = |value: &Value| value.get("tokens").and_then(Value::as_f64).unwrap_or(0.0);
        let loads_of = |value: &Value| value.get("loads").and_then(Value::as_f64).unwrap_or(0.0);
        let name_of = |value: &Value| value.get("skill").and_then(Value::as_str).unwrap_or("").to_string();
        tokens_of(right)
            .partial_cmp(&tokens_of(left))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| loads_of(right).partial_cmp(&loads_of(left)).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| name_of(left).cmp(&name_of(right)))
    });
    let mut models_out: Vec<Value> = models
        .into_iter()
        .map(|(provider, model, bucket)| {
            let mut entry = bucket_value(&bucket);
            if let Some(record) = entry.as_object_mut() {
                record.insert("provider".to_string(), Value::String(provider));
                record.insert("model".to_string(), Value::String(model));
                let processed = bucket
                    .values
                    .get("processedTokens")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                record.insert(
                    "share".to_string(),
                    Value::from(if summary_processed > 0.0 { processed / summary_processed } else { 0.0 }),
                );
            }
            entry
        })
        .collect();
    models_out.sort_by(|left, right| {
        let left_tokens = left.get("processedTokens").and_then(Value::as_f64).unwrap_or(0.0);
        let right_tokens = right.get("processedTokens").and_then(Value::as_f64).unwrap_or(0.0);
        right_tokens.partial_cmp(&left_tokens).unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut agents_out: Vec<Value> = agents
        .into_iter()
        .map(|(agent_id, bucket)| {
            let mut entry = bucket_value(&bucket);
            if let Some(record) = entry.as_object_mut() {
                record.insert("agentId".to_string(), Value::String(agent_id));
                let processed = bucket
                    .values
                    .get("processedTokens")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                record.insert(
                    "share".to_string(),
                    Value::from(if summary_processed > 0.0 { processed / summary_processed } else { 0.0 }),
                );
            }
            entry
        })
        .collect();
    agents_out.sort_by(|left, right| {
        let left_tokens = left.get("processedTokens").and_then(Value::as_f64).unwrap_or(0.0);
        let right_tokens = right.get("processedTokens").and_then(Value::as_f64).unwrap_or(0.0);
        right_tokens
            .partial_cmp(&left_tokens)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                left.get("agentId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .cmp(right.get("agentId").and_then(Value::as_str).unwrap_or(""))
            })
    });
    provider_days.sort_by(|left, right| {
        left.get("date")
            .and_then(Value::as_str)
            .unwrap_or("")
            .cmp(right.get("date").and_then(Value::as_str).unwrap_or(""))
            .then_with(|| {
                left.get("provider")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .cmp(right.get("provider").and_then(Value::as_str).unwrap_or(""))
            })
    });
    let mut out = Map::new();
    out.insert("collectionStartedAt".to_string(), Value::String(collection_started.to_string()));
    out.insert(
        "updatedAt".to_string(),
        match updated_at {
            Some(text) => Value::String(text),
            None => Value::Null,
        },
    );
    out.insert("totals".to_string(), summary);
    out.insert(
        "daily".to_string(),
        Value::Array(
            day_buckets
                .into_iter()
                .map(|(date, bucket)| {
                    let mut entry = bucket_value(&bucket);
                    if let Some(record) = entry.as_object_mut() {
                        let mut dated = Map::new();
                        dated.insert("date".to_string(), Value::String(date));
                        for (key, value) in record.clone() {
                            dated.insert(key, value);
                        }
                        return Value::Object(dated);
                    }
                    entry
                })
                .collect::<Vec<Value>>(),
        ),
    );
    out.insert("models".to_string(), Value::Array(models_out));
    out.insert("agents".to_string(), Value::Array(agents_out));
    out.insert(
        "providerDaily".to_string(),
        Value::Array(provider_days.into_iter().map(Value::Object).collect::<Vec<Value>>()),
    );
    out.insert("skills".to_string(), Value::Array(skills_out));
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "usageReportAggregateAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(aggregate(input)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_usage_report_aggregate_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_usage_report_aggregate_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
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
