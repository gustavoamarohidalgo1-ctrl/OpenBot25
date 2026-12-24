use serde_json::{Map, Value};
use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn ur_text(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    match record.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn ur_string_list(request: &Value, key: &str) -> Vec<String> {
    request
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn ur_days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn ur_civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { y + 1 } else { y }, month, day)
}

fn ur_parse_day(text: &str) -> Result<i64, String> {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return Err(invalid());
    }
    let year: i64 = text[0..4].parse().map_err(|_| invalid())?;
    let month: i64 = text[5..7].parse().map_err(|_| invalid())?;
    let day: i64 = text[8..10].parse().map_err(|_| invalid())?;
    Ok(ur_days_from_civil(year, month, day))
}

fn ur_format_day(days: i64) -> String {
    let (year, month, day) = ur_civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

#[derive(Default)]
struct UrBucket {
    token_values: [Option<f64>; 4],
    processed: f64,
    cost: Option<f64>,
    unpriced: i64,
    incomplete: i64,
    user_messages: i64,
    assistant_messages: i64,
    sessions: HashSet<String>,
    turns: HashSet<String>,
    usage_turns: HashSet<String>,
}

fn ur_add_once(known: &mut HashSet<String>, value: &str) {
    if !known.contains(value) {
        known.insert(value.to_string());
    }
}

fn ur_finish(bucket: &UrBucket) -> Value {
    let number_or_null = |value: Option<f64>| -> Value {
        value.map_or(Value::Null, |number| serde_json::json!(number))
    };
    let missing = bucket
        .turns
        .iter()
        .filter(|turn| !bucket.usage_turns.contains(*turn))
        .count() as i64;
    serde_json::json!({
        "uncachedInput": number_or_null(bucket.token_values[0]),
        "cachedInput": number_or_null(bucket.token_values[1]),
        "cacheCreation": number_or_null(bucket.token_values[2]),
        "output": number_or_null(bucket.token_values[3]),
        "processedTokens": bucket.processed,
        "estimatedCostUsd": number_or_null(bucket.cost),
        "sessions": bucket.sessions.len(),
        "userMessages": bucket.user_messages,
        "assistantMessages": bucket.assistant_messages,
        "turns": bucket.turns.len(),
        "missingUsageTurns": missing,
        "unpricedRecords": bucket.unpriced,
        "incompleteRecords": bucket.incomplete,
    })
}

fn ur_apply_record(
    bucket: &mut UrBucket,
    turn: &str,
    session: &str,
    tokens: &[Option<f64>; 4],
    cost: Option<f64>,
) {
    if tokens.iter().any(Option::is_some) {
        ur_add_once(&mut bucket.usage_turns, turn);
    }
    ur_add_once(&mut bucket.sessions, session);
    for (index, value) in tokens.iter().enumerate() {
        if let Some(amount) = value {
            bucket.token_values[index] = Some(bucket.token_values[index].unwrap_or(0.0) + amount);
            bucket.processed += amount;
        }
    }
    if tokens.iter().any(Option::is_none) {
        bucket.incomplete += 1;
    }
    match cost {
        Some(amount) => bucket.cost = Some(bucket.cost.unwrap_or(0.0) + amount),
        None => bucket.unpriced += 1,
    }
}

struct UrCell {
    date: String,
    provider: String,
    processed: f64,
    cached: Option<f64>,
    cost: Option<f64>,
}

fn usage_report_op(request: &Value) -> Result<Value, String> {
    let input = request
        .get("input")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    let start_text = ur_text(&input, "startDate")?;
    let end_text = ur_text(&input, "endDate")?;
    let start_day = ur_parse_day(&start_text)?;
    let end_day = ur_parse_day(&end_text)?;
    let records = request
        .get("records")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let activity = request
        .get("activity")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let skills = request
        .get("skills")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let records_dates = ur_string_list(request, "recordsDates");
    let activity_dates = ur_string_list(request, "activityDates");
    let skills_dates = ur_string_list(request, "skillsDates");
    let tokens_list = request
        .get("recordsTokens")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let costs_list = request
        .get("recordsCosts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let skill_loads = request
        .get("skillLoadTokens")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let skill_costs = request
        .get("skillCosts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let token_keys = ["uncachedInput", "cachedInput", "cacheCreation", "output"];
    let mut totals = UrBucket::default();
    let mut days: Vec<(String, UrBucket)> = Vec::new();
    let mut day = start_day;
    while day <= end_day {
        days.push((ur_format_day(day), UrBucket::default()));
        day += 1;
    }
    let mut models: Vec<(String, String, String, UrBucket)> = Vec::new();
    let mut agents: Vec<(String, UrBucket)> = Vec::new();
    let mut cells: Vec<UrCell> = Vec::new();
    let mut updated_at: Option<String> = None;
    for (index, row_value) in records.iter().enumerate() {
        let row = row_value.as_object().ok_or_else(invalid)?;
        let date = records_dates.get(index).cloned().unwrap_or_default();
        let Some(day_index) = days.iter().position(|(known, _)| known == &date) else {
            continue;
        };
        let occurred = ur_text(row, "occurred_at")?;
        let updated = match row.get("recorded_at") {
            Some(Value::String(text)) => text.clone(),
            _ => occurred,
        };
        if updated_at
            .as_deref()
            .is_none_or(|known| updated.as_str() > known)
        {
            updated_at = Some(updated);
        }
        let provider = ur_text(row, "provider")?;
        let model = ur_text(row, "model")?;
        let agent_id = ur_text(row, "agent_id")?;
        let model_key = serde_json::json!([provider, model]).to_string();
        let model_index = match models.iter().position(|(key, _, _, _)| key == &model_key) {
            Some(found) => found,
            None => {
                models.push((
                    model_key,
                    provider.clone(),
                    model.clone(),
                    UrBucket::default(),
                ));
                models.len() - 1
            }
        };
        let agent_index = match agents.iter().position(|(known, _)| known == &agent_id) {
            Some(found) => found,
            None => {
                agents.push((agent_id.clone(), UrBucket::default()));
                agents.len() - 1
            }
        };
        let cell_index = match cells
            .iter()
            .position(|cell| cell.date == date && cell.provider == provider)
        {
            Some(found) => found,
            None => {
                cells.push(UrCell {
                    date: date.clone(),
                    provider: provider.clone(),
                    processed: 0.0,
                    cached: None,
                    cost: None,
                });
                cells.len() - 1
            }
        };
        let tokens_value = tokens_list
            .get(index)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut tokens: [Option<f64>; 4] = [None, None, None, None];
        for (slot, key) in token_keys.iter().enumerate() {
            tokens[slot] = tokens_value.get(*key).and_then(Value::as_f64);
        }
        let cost = costs_list.get(index).and_then(Value::as_f64);
        let turn = serde_json::json!([
            row.get("agent_id").cloned().unwrap_or(Value::Null),
            row.get("provider").cloned().unwrap_or(Value::Null),
            row.get("session_id").cloned().unwrap_or(Value::Null),
            row.get("turn_id").cloned().unwrap_or(Value::Null),
        ])
        .to_string();
        let session = serde_json::json!([
            row.get("agent_id").cloned().unwrap_or(Value::Null),
            row.get("provider").cloned().unwrap_or(Value::Null),
            row.get("session_id").cloned().unwrap_or(Value::Null),
        ])
        .to_string();
        ur_apply_record(&mut totals, &turn, &session, &tokens, cost);
        ur_apply_record(&mut days[day_index].1, &turn, &session, &tokens, cost);
        ur_apply_record(&mut models[model_index].3, &turn, &session, &tokens, cost);
        ur_apply_record(&mut agents[agent_index].1, &turn, &session, &tokens, cost);
        let cell = &mut cells[cell_index];
        for value in tokens.iter().flatten() {
            cell.processed += value;
        }
        if let Some(cached) = tokens[1] {
            cell.cached = Some(cell.cached.unwrap_or(0.0) + cached);
        }
        if let Some(amount) = cost {
            cell.cost = Some(cell.cost.unwrap_or(0.0) + amount);
        }
    }
    for (index, row_value) in activity.iter().enumerate() {
        let row = row_value.as_object().ok_or_else(invalid)?;
        let date = activity_dates.get(index).cloned().unwrap_or_default();
        let Some(day_index) = days.iter().position(|(known, _)| known == &date) else {
            continue;
        };
        let occurred = ur_text(row, "occurred_at")?;
        let updated = match row.get("recorded_at") {
            Some(Value::String(text)) => text.clone(),
            _ => occurred,
        };
        if updated_at
            .as_deref()
            .is_none_or(|known| updated.as_str() > known)
        {
            updated_at = Some(updated);
        }
        let provider = ur_text(row, "provider")?;
        let model = ur_text(row, "model")?;
        let agent_id = ur_text(row, "agent_id")?;
        let model_key = serde_json::json!([provider, &model]).to_string();
        let model_index = match models.iter().position(|(key, _, _, _)| key == &model_key) {
            Some(found) => found,
            None => {
                models.push((
                    model_key,
                    provider.clone(),
                    model.clone(),
                    UrBucket::default(),
                ));
                models.len() - 1
            }
        };
        let agent_index = match agents.iter().position(|(known, _)| known == &agent_id) {
            Some(found) => found,
            None => {
                agents.push((agent_id.clone(), UrBucket::default()));
                agents.len() - 1
            }
        };
        let kind = row.get("kind").and_then(Value::as_str).unwrap_or("");
        if kind == "turn" {
            let turn = serde_json::json!([
                row.get("agent_id").cloned().unwrap_or(Value::Null),
                row.get("provider").cloned().unwrap_or(Value::Null),
                row.get("session_id").cloned().unwrap_or(Value::Null),
                row.get("turn_id").cloned().unwrap_or(Value::Null),
            ])
            .to_string();
            let session = serde_json::json!([
                row.get("agent_id").cloned().unwrap_or(Value::Null),
                row.get("provider").cloned().unwrap_or(Value::Null),
                row.get("session_id").cloned().unwrap_or(Value::Null),
            ])
            .to_string();
            for bucket in [
                &mut totals,
                &mut days[day_index].1,
                &mut models[model_index].3,
                &mut agents[agent_index].1,
            ] {
                ur_add_once(&mut bucket.turns, &turn);
                ur_add_once(&mut bucket.sessions, &session);
            }
        } else if kind == "user" {
            totals.user_messages += 1;
            days[day_index].1.user_messages += 1;
            models[model_index].3.user_messages += 1;
            agents[agent_index].1.user_messages += 1;
        } else {
            totals.assistant_messages += 1;
            days[day_index].1.assistant_messages += 1;
            models[model_index].3.assistant_messages += 1;
            agents[agent_index].1.assistant_messages += 1;
        }
    }
    let summary = ur_finish(&totals);
    let summary_processed = totals.processed;
    type SkillEntry = (String, i64, f64, Option<f64>, HashSet<String>);
    let mut skill_entries: Vec<SkillEntry> = Vec::new();
    let mut skill_tokens_total = 0.0f64;
    for (index, row_value) in skills.iter().enumerate() {
        let row = row_value.as_object().ok_or_else(invalid)?;
        let date = skills_dates.get(index).cloned().unwrap_or_default();
        if !days.iter().any(|(known, _)| known == &date) {
            continue;
        }
        let name = ur_text(row, "skill")?;
        let entry_index = match skill_entries
            .iter()
            .position(|(known, _, _, _, _)| known == &name)
        {
            Some(found) => found,
            None => {
                skill_entries.push((name.clone(), 0, 0.0, None, HashSet::new()));
                skill_entries.len() - 1
            }
        };
        let load_tokens = skill_loads.get(index).and_then(Value::as_f64);
        let tokens = load_tokens.unwrap_or(0.0);
        let entry = &mut skill_entries[entry_index];
        entry.1 += 1;
        entry.2 += tokens;
        skill_tokens_total += tokens;
        if let Some(amount) = skill_costs.get(index).and_then(Value::as_f64) {
            entry.3 = Some(entry.3.unwrap_or(0.0) + amount);
        }
        let agent_id = ur_text(row, "agent_id")?;
        ur_add_once(&mut entry.4, &agent_id);
    }
    let mut sorted_models: Vec<&(String, String, String, UrBucket)> = models.iter().collect();
    sorted_models.sort_by(|left, right| {
        right
            .3
            .processed
            .partial_cmp(&left.3.processed)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let models_final: Vec<Value> = sorted_models
        .iter()
        .map(|(_, provider, model, bucket)| {
            let share = if summary_processed != 0.0 {
                bucket.processed / summary_processed
            } else {
                0.0
            };
            let mut record = ur_finish(bucket).as_object().cloned().unwrap_or_default();
            record.insert("provider".to_string(), Value::String(provider.clone()));
            record.insert("model".to_string(), Value::String(model.clone()));
            record.insert("share".to_string(), serde_json::json!(share));
            Value::Object(record)
        })
        .collect();
    let mut out = input;
    out.insert(
        "collectionStartedAt".to_string(),
        request
            .get("collectionStartedAt")
            .cloned()
            .unwrap_or(Value::Null),
    );
    out.insert(
        "updatedAt".to_string(),
        updated_at.map_or(Value::Null, Value::String),
    );
    out.insert("totals".to_string(), summary.clone());
    let daily: Vec<Value> = days
        .iter()
        .map(|(date, bucket)| {
            let mut record = ur_finish(bucket).as_object().cloned().unwrap_or_default();
            record.insert("date".to_string(), Value::String(date.clone()));
            Value::Object(record)
        })
        .collect();
    out.insert("daily".to_string(), Value::Array(daily));
    out.insert("models".to_string(), Value::Array(models_final));
    let summary_processed_value = summary
        .get("processedTokens")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let mut sorted_agents: Vec<&(String, UrBucket)> = agents.iter().collect();
    sorted_agents.sort_by(|left, right| {
        let by_processed = right
            .1
            .processed
            .partial_cmp(&left.1.processed)
            .unwrap_or(std::cmp::Ordering::Equal);
        if by_processed != std::cmp::Ordering::Equal {
            return by_processed;
        }
        left.0.cmp(&right.0)
    });
    let agents_out: Vec<Value> = sorted_agents
        .iter()
        .map(|(agent_id, bucket)| {
            let share = if summary_processed_value != 0.0 {
                bucket.processed / summary_processed_value
            } else {
                0.0
            };
            let mut record = ur_finish(bucket).as_object().cloned().unwrap_or_default();
            record.insert("agentId".to_string(), Value::String(agent_id.clone()));
            record.insert("share".to_string(), serde_json::json!(share));
            Value::Object(record)
        })
        .collect();
    out.insert("agents".to_string(), Value::Array(agents_out));
    cells.sort_by(|left, right| {
        left.date
            .cmp(&right.date)
            .then_with(|| left.provider.cmp(&right.provider))
    });
    let cells_out: Vec<Value> = cells
        .iter()
        .map(|cell| {
            serde_json::json!({
                "date": cell.date,
                "provider": cell.provider,
                "processedTokens": cell.processed,
                "cachedInput": cell.cached.map_or(Value::Null, |value| serde_json::json!(value)),
                "estimatedCostUsd": cell.cost.map_or(Value::Null, |value| serde_json::json!(value)),
            })
        })
        .collect();
    out.insert("providerDaily".to_string(), Value::Array(cells_out));
    skill_entries.sort_by(|left, right| {
        let by_tokens = right
            .2
            .partial_cmp(&left.2)
            .unwrap_or(std::cmp::Ordering::Equal);
        if by_tokens != std::cmp::Ordering::Equal {
            return by_tokens;
        }
        let by_loads = right.1.cmp(&left.1);
        if by_loads != std::cmp::Ordering::Equal {
            return by_loads;
        }
        left.0.cmp(&right.0)
    });
    let skills_out: Vec<Value> = skill_entries
        .iter()
        .map(|(name, loads, tokens, cost, agents_seen)| {
            let share = if skill_tokens_total != 0.0 {
                tokens / skill_tokens_total
            } else {
                0.0
            };
            serde_json::json!({
                "skill": name,
                "loads": loads,
                "tokens": tokens,
                "estimatedCostUsd": cost.map_or(Value::Null, |value| serde_json::json!(value)),
                "agents": agents_seen.len(),
                "share": share,
            })
        })
        .collect();
    out.insert("skills".to_string(), Value::Array(skills_out));
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::String(Value::Object(out).to_string()),
    );
    Ok(Value::Object(result))
}

fn run_request(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "dateSlot" => {
            let time_ms = request
                .get("timeMs")
                .and_then(Value::as_f64)
                .ok_or_else(invalid)?;
            let step_ms = request
                .get("stepMs")
                .and_then(Value::as_f64)
                .ok_or_else(invalid)?;
            if step_ms == 0.0 {
                return Err(invalid());
            }
            let slot = (time_ms / step_ms).floor();
            let mut result = Map::new();
            result.insert("value".to_string(), serde_json::json!(slot));
            Ok(Value::Object(result))
        }
        "missingUsageCount" => {
            let turns = request
                .get("turns")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let usage = request
                .get("usageTurns")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let usage_strings: Vec<&str> = usage.iter().filter_map(Value::as_str).collect();
            let missing = turns
                .iter()
                .filter(|turn| {
                    turn.as_str()
                        .is_some_and(|name| !usage_strings.contains(&name))
                })
                .count();
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(missing as u64));
            Ok(Value::Object(result))
        }
        "recordCostPick" => {
            let estimated = request.get("estimated").and_then(Value::as_f64);
            let fallback = request.get("fallback").and_then(Value::as_f64);
            let value = estimated.or(fallback);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                value.map_or(Value::Null, |number| serde_json::json!(number)),
            );
            Ok(Value::Object(result))
        }
        "rangeOffsets" => {
            let start_ms = request
                .get("startMs")
                .and_then(Value::as_f64)
                .ok_or_else(invalid)?;
            let end_ms = request
                .get("endMs")
                .and_then(Value::as_f64)
                .ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert(
                "rangeStartMs".to_string(),
                serde_json::json!(start_ms - 86_400_000.0),
            );
            result.insert(
                "rangeEndMs".to_string(),
                serde_json::json!(end_ms + 172_800_000.0),
            );
            Ok(Value::Object(result))
        }
        "usageReport" => usage_report_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_usage_report_helpers_v1(
    input: *const c_char,
) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run_request(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run_request;
    use serde_json::{Value, json};

    #[test]
    fn computes_range_offsets_cost_pick_and_missing_usage() {
        let range = run_request(json!({
            "op": "rangeOffsets",
            "startMs": 1_000_000_000.0,
            "endMs": 2_000_000_000.0
        }))
        .expect("rangeOffsets");
        assert_eq!(range["rangeStartMs"], 913_600_000.0);
        assert_eq!(range["rangeEndMs"], 2_172_800_000.0);

        let picked = run_request(json!({
            "op": "recordCostPick",
            "estimated": null,
            "fallback": 0.42
        }))
        .expect("recordCostPick");
        assert_eq!(picked["value"], 0.42);

        let missing = run_request(json!({
            "op": "missingUsageCount",
            "turns": ["t1", "t2", "t3"],
            "usageTurns": ["t2"]
        }))
        .expect("missingUsageCount");
        assert_eq!(missing["value"], 2);
    }

    #[test]
    fn aggregates_usage_report_with_utf8_skills_and_models() {
        let report_raw = run_request(json!({
            "op": "usageReport",
            "input": { "startDate": "2026-01-01", "endDate": "2026-01-02", "timeZone": "UTC" },
            "collectionStartedAt": "2026-01-01T00:00:00Z",
            "records": [{
                "occurred_at": "2026-01-01T12:00:00Z",
                "recorded_at": "2026-01-01T12:00:01Z",
                "provider": "claude",
                "model": "sonnet-4",
                "agent_id": "ag-café",
                "session_id": "s1",
                "turn_id": "t1"
            }],
            "recordsDates": ["2026-01-01"],
            "recordsTokens": [{ "uncachedInput": 100, "cachedInput": 50, "cacheCreation": 0, "output": 25 }],
            "recordsCosts": [0.15],
            "activity": [{
                "occurred_at": "2026-01-01T12:00:00Z",
                "provider": "claude",
                "model": "sonnet-4",
                "agent_id": "ag-café",
                "session_id": "s1",
                "turn_id": "t1",
                "kind": "user"
            }],
            "activityDates": ["2026-01-01"],
            "skills": [{ "skill": "diseño-✨", "agent_id": "ag-café" }],
            "skillsDates": ["2026-01-01"],
            "skillLoadTokens": [40],
            "skillCosts": [0.02]
        }))
        .expect("usageReport");
        let parsed: Value = serde_json::from_str(report_raw["value"].as_str().expect("json"))
            .expect("valid report");
        assert_eq!(parsed["totals"]["processedTokens"], 175.0);
        assert_eq!(parsed["totals"]["userMessages"], 1);
        assert_eq!(parsed["daily"].as_array().expect("daily").len(), 2);
        assert_eq!(parsed["skills"][0]["skill"], "diseño-✨");
        assert_eq!(parsed["agents"][0]["agentId"], "ag-café");
    }
}
