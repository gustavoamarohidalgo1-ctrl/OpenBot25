use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, SchedulerState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

const ROUTINE_MISSED_COUNT_LIMIT: u64 = 999;
const SKIPPED_WITHOUT_KNOWN_CAUSE: &str =
    "Skipped: OpenBot did not start the routine at the scheduled time. OpenBot does not know why.";
const LONG_PROMPT_CACHE_MS: f64 = 3_600_000.0;
const ROUTINE_MINIMUM_INTERVAL_MINUTES: f64 = 3.0;
const ROUTINE_IDENTIFIER_LIMIT: usize = 128;
const ROUTINE_NAME_LIMIT: usize = 80;
const ROUTINE_INSTRUCTION_LIMIT: usize = 100_000;
const ROUTINE_CRON_LIMIT: usize = 255;
const CHECK_SCRIPT_NAME_LIMIT: usize = 128;
const CHECK_SCRIPT_FOLDER: &str = "scripts";

fn instances() -> Result<MutexGuard<'static, HashMap<u64, SchedulerState>>, String> {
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

fn bool_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn array_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, String> {
    input.get(key).and_then(Value::as_array).ok_or_else(invalid)
}

fn object_field<'a>(
    input: &'a Map<String, Value>,
    key: &str,
) -> Result<&'a Map<String, Value>, String> {
    input
        .get(key)
        .and_then(Value::as_object)
        .ok_or_else(invalid)
}

fn number_field(input: &Map<String, Value>, key: &str) -> Result<f64, String> {
    input.get(key).and_then(Value::as_f64).ok_or_else(invalid)
}

fn opt_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn opt_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn bool_value(value: bool) -> Result<Value, String> {
    Ok(Value::Bool(value))
}

fn text_value(value: impl Into<String>) -> Result<Value, String> {
    Ok(Value::String(value.into()))
}

struct SchedulerState {
    deletion_agents: IndexMap<String, bool>,
    delivery_timezones: IndexMap<String, String>,
    checking_routines: IndexMap<String, bool>,
}

impl SchedulerState {
    fn new() -> Self {
        Self {
            deletion_agents: IndexMap::new(),
            delivery_timezones: IndexMap::new(),
            checking_routines: IndexMap::new(),
        }
    }
}

fn due_action(state: &SchedulerState, input: &Map<String, Value>) -> Result<Value, String> {
    if let (Some(current), Some(due)) = (
        input.get("c").and_then(Value::as_object),
        input.get("d").and_then(Value::as_object),
    ) {
        let trigger = current
            .get("trigger")
            .and_then(Value::as_object)
            .ok_or_else(invalid)?;
        let schedule = trigger
            .get("schedule")
            .and_then(Value::as_object)
            .ok_or_else(invalid)?;
        let active = current.get("active").and_then(Value::as_bool);
        let trigger_id = trigger.get("id").and_then(Value::as_str);
        let next_run_at = trigger.get("nextRunAt").and_then(Value::as_str);
        let expected_id = due.get("triggerId").and_then(Value::as_str);
        let expected_at = due.get("nextRunAt").and_then(Value::as_str);
        let action = if active != Some(true)
            || trigger_id.is_none()
            || trigger_id != expected_id
            || next_run_at.is_none()
            || next_run_at != expected_at
        {
            "stale"
        } else if schedule.get("kind").and_then(Value::as_str) == Some("once") {
            "once"
        } else {
            let key = if let (Some(agent_id), Some(routine_id)) = (
                current.get("agentId").and_then(Value::as_str),
                current.get("id").and_then(Value::as_str),
            ) {
                format!("{agent_id}\u{0}{routine_id}")
            } else {
                return Err(invalid());
            };
            if state.checking_routines.contains_key(&key) {
                "open"
            } else {
                "inspect"
            }
        };
        return Ok(Value::from(action));
    }
    let action = if input.get("active").and_then(Value::as_bool) != Some(true)
        || text_field(input, "triggerId")? != text_field(input, "expectedId")?
        || text_field(input, "nextRunAt")? != text_field(input, "expectedAt")?
    {
        "stale"
    } else if text_field(input, "kind")? == "once" {
        "once"
    } else if state
        .checking_routines
        .contains_key(text_field(input, "key")?)
    {
        "open"
    } else {
        "inspect"
    };
    Ok(Value::from(action))
}

fn recurring_action(input: &Map<String, Value>) -> Result<Value, String> {
    let deliveries = input
        .get("deliveries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let live = deliveries
        .iter()
        .any(|status| matches!(status.as_str(), Some("queued" | "starting" | "running")));
    Ok(Value::from(if live {
        "open"
    } else if input.get("limitPolicy").and_then(Value::as_str) == Some("skip") {
        "checkLimit"
    } else {
        "run"
    }))
}

fn recurring_outcome(input: &Map<String, Value>) -> Result<Value, String> {
    let limit_policy = text_field(input, "p")?;
    let deliveries = array_field(input, "d")?;
    let usage_limited = bool_field(input, "u")?;
    let live = deliveries
        .iter()
        .any(|status| matches!(status.as_str(), Some("queued" | "starting" | "running")));
    let outcome = if live {
        "open"
    } else if limit_policy == "skip" && usage_limited {
        "usage"
    } else {
        "run"
    };
    text_value(outcome)
}

fn skipped_report(input: &Map<String, Value>) -> Result<Value, String> {
    let rows = input
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    if rows.is_empty() {
        return Ok(Value::Null);
    }
    let mut count = 0.0;
    let mut reasons = indexmap::IndexSet::new();
    let unknown = input
        .get("unknownReason")
        .and_then(Value::as_str)
        .unwrap_or(SKIPPED_WITHOUT_KNOWN_CAUSE);
    for row in rows {
        count += row
            .get("count")
            .and_then(Value::as_f64)
            .ok_or_else(invalid)?;
        reasons.insert(row.get("reason").and_then(Value::as_str).unwrap_or(unknown));
    }
    let complete = input
        .get("complete")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    Ok(
        json!({"count": count, "complete": complete, "reasons": reasons.into_iter().collect::<Vec<_>>()}),
    )
}

fn checking_key(input: &Map<String, Value>) -> Result<String, String> {
    if let Some(key) = input.get("key").and_then(Value::as_str) {
        return Ok(key.to_string());
    }
    if let (Some(agent_id), Some(routine_id)) = (
        input.get("g").and_then(Value::as_str),
        input.get("r").and_then(Value::as_str),
    ) {
        return Ok(format!("{agent_id}\u{0}{routine_id}"));
    }
    let agent_id = text_field(input, "agentId")?;
    let routine_id = text_field(input, "routineId")?;
    Ok(format!("{agent_id}\u{0}{routine_id}"))
}

fn turn_sender_timezone(
    state: &SchedulerState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let deliveries = array_field(input, "d")?;
    for entry in deliveries {
        let pair = entry.as_array().ok_or_else(invalid)?;
        if pair.len() != 2 {
            return Err(invalid());
        }
        let delivery_id = pair[0].as_str().ok_or_else(invalid)?;
        let user_sender = pair[1].as_bool().ok_or_else(invalid)?;
        if user_sender && let Some(timezone) = state.delivery_timezones.get(delivery_id) {
            return Ok(Value::String(timezone.clone()));
        }
    }
    Ok(Value::Null)
}

fn runs_too_far_apart_for_long_cache(input: &Map<String, Value>) -> Result<Value, String> {
    let routines = array_field(input, "r")?;
    let now_ms = number_field(input, "n")?;
    let mut near = false;
    for entry in routines {
        let pair = entry.as_array().ok_or_else(invalid)?;
        if pair.len() != 2 {
            return Err(invalid());
        }
        let active = pair[0].as_bool().ok_or_else(invalid)?;
        if !active {
            continue;
        }
        if let Some(next_ms) = pair[1].as_f64()
            && next_ms - now_ms <= LONG_PROMPT_CACHE_MS
        {
            near = true;
            break;
        }
    }
    bool_value(!near)
}

fn has_active_runs(input: &Map<String, Value>) -> Result<Value, String> {
    let groups = array_field(input, "g")?;
    for group in groups {
        let waits = opt_bool(group, "w").ok_or_else(invalid)?;
        let runs = group
            .get("r")
            .and_then(Value::as_array)
            .ok_or_else(invalid)?;
        if !waits && !runs.is_empty() {
            return bool_value(true);
        }
        for run in runs {
            let pair = run.as_array().ok_or_else(invalid)?;
            if pair.len() != 2 {
                return Err(invalid());
            }
            let status = pair[0].as_str().ok_or_else(invalid)?;
            if !waits || status != "queued" {
                return bool_value(true);
            }
            if matches!(pair[1].as_str(), Some("starting" | "running")) {
                return bool_value(true);
            }
        }
    }
    bool_value(false)
}

fn quiet_run(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = text_field(input, "k")?;
    let source = input.get("s").and_then(Value::as_str);
    let quiet = kind == "scheduled" || source == Some("script") || source == Some("webhook");
    bool_value(quiet)
}

fn parse_two_digits(bytes: &[u8], index: usize) -> Option<i64> {
    let first = *bytes.get(index)?;
    let second = *bytes.get(index + 1)?;
    if !first.is_ascii_digit() || !second.is_ascii_digit() {
        return None;
    }
    Some(i64::from(first - b'0') * 10 + i64::from(second - b'0'))
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted_year = year - if month <= 2 { 1 } else { 0 };
    let era = if adjusted_year >= 0 {
        adjusted_year
    } else {
        adjusted_year - 399
    } / 400;
    let year_of_era = adjusted_year - era * 400;
    let adjusted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * adjusted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn parse_date_prefix(bytes: &[u8]) -> Option<(i64, usize)> {
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year = parse_two_digits(bytes, 0)? * 100 + parse_two_digits(bytes, 2)?;
    let month = parse_two_digits(bytes, 5)?;
    let day = parse_two_digits(bytes, 8)?;
    if year < 100 || !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some((days_from_civil(year, month, day), 10))
}

fn parse_iso_ms(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let (days, mut index) = parse_date_prefix(bytes)?;
    if index == bytes.len() {
        return Some(days * 86_400_000);
    }
    if !matches!(bytes[index], b'T' | b't' | b' ') {
        return None;
    }
    index += 1;
    let hour = parse_two_digits(bytes, index)?;
    index += 2;
    if bytes.get(index) != Some(&b':') {
        return None;
    }
    index += 1;
    let minute = parse_two_digits(bytes, index)?;
    index += 2;
    if hour > 23 || minute > 59 {
        return None;
    }
    let mut second = 0;
    let mut millisecond = 0;
    if bytes.get(index) == Some(&b':') {
        index += 1;
        second = parse_two_digits(bytes, index)?;
        index += 2;
        if second > 59 {
            return None;
        }
        if bytes.get(index) == Some(&b'.') {
            index += 1;
            let start = index;
            let mut digits = 0;
            let mut value = 0;
            while index < bytes.len() && bytes[index].is_ascii_digit() {
                if digits < 3 {
                    value = value * 10 + i64::from(bytes[index] - b'0');
                    digits += 1;
                }
                index += 1;
            }
            if index == start {
                return None;
            }
            while digits < 3 {
                value *= 10;
                digits += 1;
            }
            millisecond = value;
        }
    }
    let mut offset_minutes = 0;
    if index < bytes.len() {
        match bytes[index] {
            b'Z' | b'z' => {
                index += 1;
                if index != bytes.len() {
                    return None;
                }
            }
            b'+' | b'-' => {
                let sign = if bytes[index] == b'-' { -1 } else { 1 };
                index += 1;
                let offset_hour = parse_two_digits(bytes, index)?;
                index += 2;
                if bytes.get(index) == Some(&b':') {
                    index += 1;
                }
                let offset_minute = parse_two_digits(bytes, index)?;
                index += 2;
                if index != bytes.len() || offset_hour > 23 || offset_minute > 59 {
                    return None;
                }
                offset_minutes = sign * (offset_hour * 60 + offset_minute);
            }
            _ => return None,
        }
    }
    let local_ms =
        days * 86_400_000 + hour * 3_600_000 + minute * 60_000 + second * 1_000 + millisecond;
    Some(local_ms - offset_minutes * 60_000)
}

fn retries_after_restart(input: &Map<String, Value>) -> Result<Value, String> {
    let run = input.get("r").and_then(Value::as_object);
    let routine = input.get("t").and_then(Value::as_object);
    let later = array_field(input, "l")?;
    let now_ms = number_field(input, "n")?;
    let run_found = run.is_some();
    let routine_found = routine.is_some();
    let run_scheduled = run
        .and_then(|value| value.get("kind"))
        .and_then(Value::as_str)
        == Some("scheduled");
    let run_has_source = run.map_or(false, |value| value.contains_key("source"));
    let run_status = run
        .and_then(|value| value.get("status"))
        .and_then(Value::as_str);
    let run_status_eligible =
        run_found && matches!(run_status, Some("queued" | "running" | "needs-attention"));
    let missed_run_once = routine
        .and_then(|value| value.get("missedPolicy"))
        .and_then(Value::as_str)
        == Some("run-once");
    let trigger = routine
        .and_then(|value| value.get("trigger"))
        .and_then(Value::as_object);
    let trigger_is_schedule = trigger
        .and_then(|value| value.get("kind"))
        .and_then(Value::as_str)
        == Some("schedule");
    let run_trigger_id = run
        .and_then(|value| value.get("triggerId"))
        .and_then(Value::as_str);
    let routine_trigger_id = trigger
        .and_then(|value| value.get("id"))
        .and_then(Value::as_str);
    let trigger_id_matches = run_found
        && routine_found
        && trigger_is_schedule
        && match (run_trigger_id, routine_trigger_id) {
            (Some(left), Some(right)) => left == right,
            _ => false,
        };
    let routine_updated_ms = routine
        .and_then(|value| value.get("updatedAt"))
        .and_then(Value::as_str)
        .and_then(parse_iso_ms);
    let run_created_ms = run
        .and_then(|value| value.get("createdAt"))
        .and_then(Value::as_str)
        .and_then(parse_iso_ms);
    let routine_updated_after_run = run_found
        && routine_found
        && match (routine_updated_ms, run_created_ms) {
            (Some(updated), Some(created)) => updated > created,
            _ => false,
        };
    let schedule = trigger
        .and_then(|value| value.get("schedule"))
        .and_then(Value::as_object);
    let trigger_once = routine_found
        && trigger_is_schedule
        && schedule
            .and_then(|value| value.get("kind"))
            .and_then(Value::as_str)
            == Some("once");
    let routine_active = routine
        .and_then(|value| value.get("active"))
        .and_then(Value::as_bool)
        == Some(true);
    let next_run_at_ms = trigger
        .and_then(|value| value.get("nextRunAt"))
        .and_then(Value::as_str)
        .and_then(parse_iso_ms);
    let next_run_in_future = routine_found
        && trigger_is_schedule
        && next_run_at_ms.map_or(false, |next| next as f64 > now_ms);
    let mut has_later_scheduled = false;
    if run_found
        && routine_found
        && let Some(scheduled_for) = run
            .and_then(|value| value.get("scheduledFor"))
            .and_then(Value::as_str)
    {
        for other in later {
            if opt_str(other, "kind") == Some("scheduled")
                && let Some(other_scheduled_for) = opt_str(other, "scheduledFor")
                && other_scheduled_for > scheduled_for
            {
                has_later_scheduled = true;
                break;
            }
        }
    }
    let eligible = run_found
        && run_scheduled
        && !run_has_source
        && run_status_eligible
        && routine_found
        && missed_run_once
        && trigger_is_schedule
        && trigger_id_matches
        && !routine_updated_after_run;
    let retries = if !eligible {
        false
    } else if trigger_once {
        true
    } else {
        routine_active && next_run_in_future && !has_later_scheduled
    };
    bool_value(retries)
}

fn queued_reason(hold: &str) -> String {
    match hold {
        "active-turn" => "Waiting: another turn still runs in the same chat. This run starts when that turn ends.".to_string(),
        "provider-start" => {
            "Waiting: the provider did not start a new chat in time. OpenBot tries again later.".to_string()
        }
        "usage-limit" => {
            "Waiting: the provider usage limit is reached. This run starts when the limit resets.".to_string()
        }
        "sign-in" => {
            "Waiting: the provider needs sign-in on the computer that runs OpenBot. This run starts after sign-in."
                .to_string()
        }
        other => format!("Waiting in the agent's queue ({other})."),
    }
}

fn build_skipped_runs(scheduled_for: &str, until: Option<&str>, count: u64) -> Value {
    let mut skipped = Map::new();
    skipped.insert(
        "scheduledFor".to_string(),
        Value::String(scheduled_for.to_string()),
    );
    if let Some(until) = until {
        skipped.insert("until".to_string(), Value::String(until.to_string()));
    }
    if count > ROUTINE_MISSED_COUNT_LIMIT {
        skipped.insert(
            "moreThan".to_string(),
            Value::from(ROUTINE_MISSED_COUNT_LIMIT),
        );
    } else {
        skipped.insert("count".to_string(), Value::from(count));
    }
    Value::Object(skipped)
}

fn last_run_view(input: &Map<String, Value>) -> Result<Value, String> {
    let status = text_field(input, "s")?;
    let at = text_field(input, "a")?;
    let missed = bool_field(input, "m")?;
    let scheduled_for = text_field(input, "f")?;
    let missed_until = input.get("u").and_then(Value::as_str);
    let missed_count = input.get("c").and_then(Value::as_u64).unwrap_or(0);
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String(status.to_string()));
    out.insert("at".to_string(), Value::String(at.to_string()));
    if missed {
        out.insert(
            "skipped".to_string(),
            build_skipped_runs(scheduled_for, missed_until, missed_count),
        );
    }
    let reason = match input.get("e") {
        Some(Value::String(text)) => {
            if text.is_empty() {
                None
            } else {
                Some(text.clone())
            }
        }
        Some(Value::Null) | None => {
            if missed {
                Some(SKIPPED_WITHOUT_KNOWN_CAUSE.to_string())
            } else if let Some(hold) = input.get("h").and_then(Value::as_str) {
                Some(queued_reason(hold))
            } else {
                None
            }
        }
        Some(_) => return Err(invalid()),
    };
    if let Some(reason) = reason
        && !reason.is_empty()
    {
        out.insert("reason".to_string(), Value::String(reason));
    }
    Ok(Value::Object(out))
}

fn enqueue_input(input: &Map<String, Value>) -> Result<Value, String> {
    let mode = text_field(input, "m")?;
    let agent_id = text_field(input, "g")?;
    let run = object_field(input, "r")?;
    let sender = json!({
        "kind": "routine",
        "routineId": text_field(run, "routineId")?,
        "runId": text_field(run, "id")?,
        "routineName": text_field(run, "routineName")?,
        "scheduledFor": text_field(run, "scheduledFor")?
    });
    let mut out = Map::new();
    if mode == "handoff" {
        out.insert("sender".to_string(), sender);
        out.insert("recipientAgentIds".to_string(), json!([agent_id]));
        out.insert(
            "text".to_string(),
            Value::String(text_field(input, "t")?.to_string()),
        );
        out.insert("draftIds".to_string(), json!([]));
        let source_paths = input
            .get("sp")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        out.insert("sourcePaths".to_string(), Value::Array(source_paths));
        out.insert("replyToMessageId".to_string(), Value::Null);
        out.insert(
            "idempotencyKey".to_string(),
            Value::String(text_field(input, "k")?.to_string()),
        );
        return Ok(Value::Object(out));
    }
    if mode != "run" && mode != "wake" {
        return Err(invalid());
    }
    let task_id = match input.get("tid") {
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Null) | None => None,
        Some(_) => return Err(invalid()),
    };
    if let Some(task_id) = &task_id {
        out.insert("taskId".to_string(), Value::String(task_id.clone()));
    }
    out.insert("sender".to_string(), sender);
    out.insert("recipientAgentIds".to_string(), json!([agent_id]));
    out.insert(
        "text".to_string(),
        Value::String(text_field(run, "instruction")?.to_string()),
    );
    out.insert("draftIds".to_string(), json!([]));
    out.insert("replyToMessageId".to_string(), Value::Null);
    let idempotency_key = if mode == "wake" {
        let run_delivery_id = text_field(input, "rid")?;
        let task_part = task_id.as_deref().unwrap_or("chat");
        format!("routine-wait:{run_delivery_id}:{task_part}")
    } else {
        let trigger_id = run.get("triggerId").and_then(Value::as_str);
        match trigger_id {
            Some(trigger) if !trigger.is_empty() => {
                format!("routine:{trigger}:{}", text_field(run, "scheduledFor")?)
            }
            _ => format!("routine:manual:{}", text_field(run, "id")?),
        }
    };
    out.insert("idempotencyKey".to_string(), Value::String(idempotency_key));
    Ok(Value::Object(out))
}

fn check_script_action(input: &Map<String, Value>) -> Result<Value, String> {
    let active = bool_field(input, "a")?;
    let agent_stays = bool_field(input, "g")?;
    let skips = bool_field(input, "s")?;
    let action = if !active {
        "list"
    } else if !agent_stays {
        "cancel"
    } else if skips {
        "succeed"
    } else {
        "none"
    };
    text_value(action)
}

fn interrupt_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let runs = array_field(input, "r")?;
    let mut await_drain = false;
    let mut parsed = Vec::with_capacity(runs.len());
    for entry in runs {
        let values = entry.as_array().ok_or_else(invalid)?;
        if values.len() != 3 {
            return Err(invalid());
        }
        let has_delivery = values[0].as_bool().ok_or_else(invalid)?;
        let status = values[1].as_str().map(str::to_string);
        let turn_id = values[2]
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_string);
        if has_delivery && status.as_deref() == Some("starting") && turn_id.is_none() {
            await_drain = true;
        }
        parsed.push((has_delivery, status, turn_id));
    }
    let mut indices = Vec::new();
    let mut turns: Vec<String> = Vec::new();
    let mut start_error = false;
    for (index, entry) in parsed.into_iter().enumerate() {
        let (has_delivery, status, turn_id) = entry;
        if !has_delivery {
            indices.push(Value::from(index as u64));
            continue;
        }
        let Some(status) = status else {
            continue;
        };
        if status == "queued" {
            indices.push(Value::from(index as u64));
            continue;
        }
        if status != "starting" && status != "running" {
            continue;
        }
        let Some(turn_id) = turn_id else {
            start_error = true;
            break;
        };
        indices.push(Value::from(index as u64));
        if !turns.iter().any(|existing| existing == &turn_id) {
            turns.push(turn_id);
        }
    }
    Ok(json!({
        "awaitDrain": await_drain,
        "startError": start_error,
        "indices": indices,
        "turns": turns
    }))
}

fn interaction_retry_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let delivery_id_present = bool_field(input, "d")?;
    let current_found = bool_field(input, "c")?;
    let current_status = input.get("s").and_then(Value::as_str).unwrap_or("");
    let target_status = input.get("t").and_then(Value::as_str).unwrap_or("");
    let proceed = delivery_id_present
        && current_found
        && current_status != target_status
        && ((target_status == "running" && current_status == "needs-attention")
            || (target_status == "needs-attention" && current_status == "running"));
    bool_value(proceed)
}

fn run_id_of(value: &Value) -> Result<String, String> {
    opt_str(value, "id").map(str::to_string).ok_or_else(invalid)
}

fn runs_to_cancel_on_deletion(input: &Map<String, Value>) -> Result<Value, String> {
    let current = array_field(input, "c")?;
    let interrupted = array_field(input, "i")?;
    let mut order: Vec<String> = Vec::new();
    let mut current_runs: HashMap<String, (Value, bool, Option<String>)> = HashMap::new();
    for entry in current {
        let run = entry.get("r").ok_or_else(invalid)?.clone();
        let id = run_id_of(&run)?;
        let delivery_id = opt_str(&run, "deliveryId").filter(|text| !text.is_empty());
        let has_delivery = delivery_id.is_some();
        let delivery_status = opt_str(entry, "s").map(str::to_string);
        if !current_runs.contains_key(&id) {
            order.push(id.clone());
        }
        current_runs.insert(id, (run, has_delivery, delivery_status));
    }
    let mut runs: Vec<Value> = Vec::new();
    for run in interrupted {
        let id = run_id_of(run)?;
        match current_runs.get(&id) {
            Some((current_run, _, _)) => runs.push(current_run.clone()),
            None => runs.push(run.clone()),
        }
    }
    let mut known: HashSet<String> = HashSet::new();
    for run in &runs {
        known.insert(run_id_of(run)?);
    }
    for id in order {
        if known.contains(&id) {
            continue;
        }
        if let Some((run, has_delivery, delivery_status)) = current_runs.get(&id)
            && (!*has_delivery || delivery_status.as_deref() == Some("queued"))
        {
            runs.push(run.clone());
        }
    }
    Ok(Value::Array(runs))
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn js_trim_lower(text: &str) -> String {
    text.trim().to_lowercase()
}

fn tool_string(
    value: Option<&Value>,
    field: &str,
    limit: usize,
    required_message: &str,
) -> Result<String, String> {
    let is_string = matches!(value, Some(Value::String(_)));
    let text = match value {
        Some(Value::String(text)) => text.as_str(),
        _ => "",
    };
    if !is_string || text.trim().is_empty() {
        return Err(required_message.to_string());
    }
    if utf16_len(text) > limit {
        return Err(format!("{field} is too long."));
    }
    Ok(text.to_string())
}

fn active_from_args(args: &Map<String, Value>) -> Result<bool, String> {
    match args.get("active") {
        None => Ok(true),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err("active must be a boolean.".to_string()),
    }
}

fn policies_from_args(args: &Map<String, Value>) -> Result<Vec<(&'static str, Value)>, String> {
    let mut policies = Vec::new();
    if let Some(value) = args.get("limitPolicy") {
        match value.as_str() {
            Some(text) if text == "wait" || text == "skip" => {
                policies.push(("limitPolicy", Value::String(text.to_string())))
            }
            _ => return Err("limitPolicy must be one of: wait, skip.".to_string()),
        }
    }
    if let Some(value) = args.get("missedPolicy") {
        match value.as_str() {
            Some(text) if text == "skip" || text == "run-once" => {
                policies.push(("missedPolicy", Value::String(text.to_string())))
            }
            _ => return Err("missedPolicy must be one of: skip, run-once.".to_string()),
        }
    }
    Ok(policies)
}

fn run_place_from_args(args: &Map<String, Value>) -> Result<Option<String>, String> {
    match args.get("runIn") {
        None => Ok(None),
        Some(Value::String(text)) if text == "chat" || text == "thread" => Ok(Some(text.clone())),
        Some(_) => Err("runIn must be one of: chat, thread.".to_string()),
    }
}

fn check_script_name(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    if utf16_len(text) > CHECK_SCRIPT_NAME_LIMIT || text.contains("..") {
        return None;
    }
    let mut chars = text.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphanumeric() || first == '_') {
        return None;
    }
    for character in chars {
        if !(character.is_ascii_alphanumeric()
            || character == '.'
            || character == '_'
            || character == '-')
        {
            return None;
        }
    }
    Some(text.to_string())
}

fn check_script_error() -> String {
    format!(
        "checkScript must be the file name of a script in the agent's {CHECK_SCRIPT_FOLDER} folder, with no folder part."
    )
}

fn created_check_script_from_args(args: &Map<String, Value>) -> Result<Option<Value>, String> {
    match args.get("checkScript") {
        None => Ok(None),
        Some(value) => match check_script_name(value) {
            Some(name) => Ok(Some(Value::String(name))),
            None => Err(check_script_error()),
        },
    }
}

fn update_check_script_from_args(args: &Map<String, Value>) -> Result<Option<Value>, String> {
    match args.get("checkScript") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(Value::Null)),
        Some(Value::String(text)) if text.is_empty() => Ok(Some(Value::Null)),
        Some(value) => match check_script_name(value) {
            Some(name) => Ok(Some(Value::String(name))),
            None => Err(check_script_error()),
        },
    }
}

fn is_hhmm(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 5 || bytes[2] != b':' {
        return false;
    }
    let Some(hour) = parse_two_digits(bytes, 0) else {
        return false;
    };
    let Some(minute) = parse_two_digits(bytes, 3) else {
        return false;
    };
    hour <= 23 && minute <= 59
}

fn is_routine_time(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::String(text)) if is_hhmm(text))
}

fn is_integer_in_range(value: Option<&Value>, minimum: i64, maximum: i64) -> bool {
    match value {
        Some(Value::Number(number)) => number
            .as_i64()
            .map_or(false, |value| value >= minimum && value <= maximum),
        _ => false,
    }
}

fn is_routine_date(value: Option<&Value>) -> bool {
    let Some(Value::String(text)) = value else {
        return false;
    };
    let bytes = text.as_bytes();
    let Some((_, consumed)) = parse_date_prefix(bytes) else {
        return false;
    };
    consumed == bytes.len()
}

fn is_routine_day_selection(value: &Value) -> bool {
    let Some(kind) = opt_str(value, "kind") else {
        return false;
    };
    if kind == "every-day" {
        return true;
    }
    let Some(days) = value.get("days").and_then(Value::as_array) else {
        return false;
    };
    if days.is_empty() {
        return false;
    }
    let (minimum, maximum) = if kind == "days-of-week" {
        (0, 6)
    } else if kind == "days-of-month" {
        (1, 31)
    } else {
        return false;
    };
    days.iter()
        .all(|day| is_integer_in_range(Some(day), minimum, maximum))
}

fn is_routine_time_selection(value: &Value) -> bool {
    let Some(kind) = opt_str(value, "kind") else {
        return false;
    };
    if kind == "at-time" {
        return is_routine_time(value.get("time"));
    }
    if kind != "every" {
        return false;
    }
    is_integer_in_range(value.get("amount"), 1, 100_000)
        && matches!(opt_str(value, "unit"), Some("minutes" | "hours"))
}

fn is_routine_schedule(value: &Value) -> bool {
    let Some(kind) = opt_str(value, "kind") else {
        return false;
    };
    match kind {
        "hourly" => is_integer_in_range(value.get("minute"), 0, 59),
        "daily" | "weekdays" => is_routine_time(value.get("time")),
        "weekly" => {
            is_integer_in_range(value.get("weekday"), 0, 6) && is_routine_time(value.get("time"))
        }
        "monthly" => {
            is_integer_in_range(value.get("day"), 1, 31) && is_routine_time(value.get("time"))
        }
        "interval" => {
            is_integer_in_range(value.get("amount"), 1, 100_000)
                && matches!(opt_str(value, "unit"), Some("minutes" | "hours" | "days"))
                && opt_str(value, "anchorAt").map_or(false, |anchor| parse_iso_ms(anchor).is_some())
        }
        "advanced" => {
            let Some(months) = value.get("months").and_then(Value::as_array) else {
                return false;
            };
            if months.is_empty()
                || !months
                    .iter()
                    .all(|month| is_integer_in_range(Some(month), 1, 12))
            {
                return false;
            }
            let Some(days) = value.get("days") else {
                return false;
            };
            let Some(time) = value.get("time") else {
                return false;
            };
            is_routine_day_selection(days) && is_routine_time_selection(time)
        }
        "custom" => match opt_str(value, "expression") {
            Some(expression) => {
                let length = utf16_len(expression);
                length > 0 && length <= ROUTINE_CRON_LIMIT
            }
            None => false,
        },
        "once" => is_routine_date(value.get("date")) && is_routine_time(value.get("time")),
        _ => false,
    }
}

fn interval_minutes(amount: f64, unit: &str) -> f64 {
    if unit == "minutes" {
        amount
    } else if unit == "hours" {
        amount * 60.0
    } else {
        amount * 1440.0
    }
}

fn schedule_value(args: &Map<String, Value>) -> Result<Value, (String, bool)> {
    let Some(schedule) = args
        .get("schedule")
        .filter(|value| is_routine_schedule(value))
    else {
        return Err(("The routine schedule is invalid.".to_string(), false));
    };
    let kind = opt_str(schedule, "kind").unwrap_or("");
    if kind == "interval" {
        let amount = schedule
            .get("amount")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let unit = opt_str(schedule, "unit").unwrap_or("");
        if interval_minutes(amount, unit) < ROUTINE_MINIMUM_INTERVAL_MINUTES {
            return Err(("Routine intervals must be at least 3 minutes. Use 3 minutes or more, or a daily, weekly, or cron schedule.".to_string(), false));
        }
    }
    if kind == "advanced"
        && let Some(time) = schedule.get("time")
        && opt_str(time, "kind") == Some("every")
    {
        let amount = time.get("amount").and_then(Value::as_f64).unwrap_or(0.0);
        let unit = opt_str(time, "unit").unwrap_or("");
        if interval_minutes(amount, unit) < ROUTINE_MINIMUM_INTERVAL_MINUTES {
            return Err(("Routine intervals must be at least 3 minutes. Use 3 minutes or more, or a fixed time.".to_string(), false));
        }
    }
    Ok(schedule.clone())
}

fn plan_error(message: String, plain: bool) -> Value {
    json!({"e": message, "p": plain})
}

fn free_name_error(existing: &[Value], name: &str, suffix: &str) -> Option<String> {
    let wanted = js_trim_lower(name);
    for routine in existing {
        let pair = routine.as_array()?;
        if pair.len() != 2 {
            continue;
        }
        let existing_name = pair[1].as_str().unwrap_or("");
        if js_trim_lower(existing_name) == wanted {
            let id = pair[0].as_str().unwrap_or("");
            return Some(format!(
                "Routine \"{existing_name}\" already exists with routineId {id}. {suffix}"
            ));
        }
    }
    None
}

fn tool_kind(tool: &str) -> Option<(&'static str, &'static [&'static str])> {
    match tool {
        "list_routines" => Some(("list", &["agentId", "routineId"])),
        "create_routine" => Some((
            "create",
            &[
                "agentId",
                "name",
                "instruction",
                "schedule",
                "active",
                "timezone",
                "limitPolicy",
                "missedPolicy",
                "runIn",
                "checkScript",
            ],
        )),
        "create_webhook_routine" => Some((
            "createWebhook",
            &[
                "agentId",
                "name",
                "instruction",
                "eventType",
                "filters",
                "active",
                "limitPolicy",
                "runIn",
            ],
        )),
        "update_webhook_routine" => Some((
            "updateWebhook",
            &[
                "agentId",
                "routineId",
                "name",
                "instruction",
                "eventType",
                "filters",
                "active",
                "limitPolicy",
                "runIn",
            ],
        )),
        "update_routine" => Some((
            "update",
            &[
                "agentId",
                "routineId",
                "name",
                "instruction",
                "schedule",
                "active",
                "limitPolicy",
                "missedPolicy",
                "runIn",
                "checkScript",
            ],
        )),
        "delete_routine" => Some(("delete", &["agentId", "routineId"])),
        "test_routine" => Some(("test", &["agentId", "routineId"])),
        _ => None,
    }
}

fn tool_start(input: &Map<String, Value>) -> Result<Value, String> {
    let tool = text_field(input, "t")?;
    let Some((action, allowed)) = tool_kind(tool) else {
        return Ok(json!({"a": "none"}));
    };
    let Some(args) = input.get("a").and_then(Value::as_object) else {
        return Ok(plan_error(
            "Routine tool arguments are required.".to_string(),
            false,
        ));
    };
    for key in args.keys() {
        if !allowed.contains(&key.as_str()) {
            return Ok(plan_error(
                format!("Unexpected routine argument: {key}."),
                false,
            ));
        }
    }
    let agent_id = match args.get("agentId") {
        None => text_field(input, "s")?.to_string(),
        Some(value) => match tool_string(
            Some(value),
            "agentId",
            ROUTINE_IDENTIFIER_LIMIT,
            "agentId is required.",
        ) {
            Ok(value) => value,
            Err(message) => return Ok(plan_error(message, false)),
        },
    };
    Ok(json!({
        "a": action,
        "g": agent_id,
        "r": Value::Object(args.clone())
    }))
}

fn tool_list_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let args = object_field(input, "a")?;
    match args.get("routineId") {
        None => Ok(json!({"r": null})),
        Some(value) => match tool_string(
            Some(value),
            "routineId",
            ROUTINE_IDENTIFIER_LIMIT,
            "routineId is required.",
        ) {
            Ok(routine_id) => Ok(json!({"r": routine_id})),
            Err(message) => Ok(plan_error(message, false)),
        },
    }
}

fn tool_routine_id(input: &Map<String, Value>) -> Result<Value, String> {
    let args = object_field(input, "a")?;
    match tool_string(
        args.get("routineId"),
        "routineId",
        ROUTINE_IDENTIFIER_LIMIT,
        "routineId is required.",
    ) {
        Ok(routine_id) => Ok(json!({"r": routine_id})),
        Err(message) => Ok(plan_error(message, false)),
    }
}

fn tool_routine_missing(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "g")?;
    let routine_id = text_field(input, "r")?;
    let message = match input.get("o").and_then(Value::as_object) {
        Some(owner) => {
            let owner_name = owner.get("n").and_then(Value::as_str).unwrap_or("");
            let owner_id = owner.get("i").and_then(Value::as_str).unwrap_or("");
            format!(
                "{routine_id} is the trigger.id of routine \"{owner_name}\", not a routineId. Use its routineId {owner_id}."
            )
        }
        None => format!(
            "No routine of agent {agent_id} has routineId {routine_id}. Call list_routines and use the id of the routine, not its trigger.id."
        ),
    };
    Ok(Value::String(message))
}

fn tool_create_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let args = object_field(input, "a")?;
    let agent_id = text_field(input, "g")?;
    let sender_agent_id = text_field(input, "s")?;
    let timezone_default = text_field(input, "z")?;
    let existing = array_field(input, "x")?;
    if agent_id != sender_agent_id
        && let Some(value) = args.get("checkScript")
        && !value.is_null()
        && value.as_str() != Some("")
    {
        return Ok(plan_error(
            "checkScript runs in the workspace of the routine's agent. Only that agent can set it. Leave checkScript out for another agent's routine.".to_string(),
            false,
        ));
    }
    let active = match active_from_args(args) {
        Ok(value) => value,
        Err(message) => return Ok(plan_error(message, false)),
    };
    let timezone = match args.get("timezone") {
        Some(value) => match tool_string(
            Some(value),
            "timezone",
            ROUTINE_IDENTIFIER_LIMIT,
            "A routine timezone is required.",
        ) {
            Ok(value) => value,
            Err(message) => return Ok(plan_error(message, false)),
        },
        None => timezone_default.to_string(),
    };
    let name = match tool_string(
        args.get("name"),
        "name",
        ROUTINE_NAME_LIMIT,
        "A routine name is required.",
    ) {
        Ok(value) => value,
        Err(message) => return Ok(plan_error(message, false)),
    };
    if let Some(message) = free_name_error(
        existing,
        &name,
        "Call update_routine to change it instead of creating another.",
    ) {
        return Ok(plan_error(message, false));
    }
    let instruction = match tool_string(
        args.get("instruction"),
        "instruction",
        ROUTINE_INSTRUCTION_LIMIT,
        "A routine instruction is required.",
    ) {
        Ok(value) => value,
        Err(message) => return Ok(plan_error(message, false)),
    };
    let schedule = match schedule_value(args) {
        Ok(value) => value,
        Err((message, plain)) => return Ok(plan_error(message, plain)),
    };
    let policies = match policies_from_args(args) {
        Ok(value) => value,
        Err(message) => return Ok(plan_error(message, false)),
    };
    let run_place = match run_place_from_args(args) {
        Ok(value) => value,
        Err(message) => return Ok(plan_error(message, false)),
    };
    let check_script = match created_check_script_from_args(args) {
        Ok(value) => value,
        Err(message) => return Ok(plan_error(message, false)),
    };
    let mut plan = Map::new();
    plan.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    plan.insert("name".to_string(), Value::String(name));
    plan.insert("instruction".to_string(), Value::String(instruction));
    plan.insert("active".to_string(), Value::Bool(active));
    plan.insert("timezone".to_string(), Value::String(timezone));
    plan.insert("schedule".to_string(), schedule);
    for (key, value) in policies {
        plan.insert(key.to_string(), value);
    }
    if let Some(run_in) = run_place {
        plan.insert("runIn".to_string(), Value::String(run_in));
    }
    if let Some(check_script) = check_script {
        plan.insert("checkScript".to_string(), check_script);
    }
    Ok(json!({"i": Value::Object(plan)}))
}

fn tool_update_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let args = object_field(input, "a")?;
    let agent_id = text_field(input, "g")?;
    let sender_agent_id = text_field(input, "s")?;
    let policies = match policies_from_args(args) {
        Ok(value) => value,
        Err(message) => return Ok(plan_error(message, false)),
    };
    let run_place = match run_place_from_args(args) {
        Ok(value) => value,
        Err(message) => return Ok(plan_error(message, false)),
    };
    let check_script = match update_check_script_from_args(args) {
        Ok(value) => value,
        Err(message) => return Ok(plan_error(message, false)),
    };
    let routine_id = match tool_string(
        args.get("routineId"),
        "routineId",
        ROUTINE_IDENTIFIER_LIMIT,
        "routineId is required.",
    ) {
        Ok(value) => value,
        Err(message) => return Ok(plan_error(message, false)),
    };
    if agent_id != sender_agent_id
        && let Some(value) = args.get("checkScript")
        && !value.is_null()
        && value.as_str() != Some("")
    {
        return Ok(plan_error(
            "checkScript runs in the workspace of the routine's agent. Only that agent can set it. Leave checkScript out for another agent's routine.".to_string(),
            false,
        ));
    }
    let name = match args.get("name") {
        Some(value) => match tool_string(
            Some(value),
            "name",
            ROUTINE_NAME_LIMIT,
            "A routine name is required.",
        ) {
            Ok(value) => Some(value),
            Err(message) => return Ok(plan_error(message, false)),
        },
        None => None,
    };
    let instruction = match args.get("instruction") {
        Some(value) => match tool_string(
            Some(value),
            "instruction",
            ROUTINE_INSTRUCTION_LIMIT,
            "A routine instruction is required.",
        ) {
            Ok(value) => Some(value),
            Err(message) => return Ok(plan_error(message, false)),
        },
        None => None,
    };
    let active = if args.contains_key("active") {
        match active_from_args(args) {
            Ok(value) => Some(value),
            Err(message) => return Ok(plan_error(message, false)),
        }
    } else {
        None
    };
    let schedule = if args.contains_key("schedule") {
        match schedule_value(args) {
            Ok(value) => Some(value),
            Err((message, plain)) => return Ok(plan_error(message, plain)),
        }
    } else {
        None
    };
    let has_update = !policies.is_empty()
        || run_place.is_some()
        || check_script.is_some()
        || name.is_some()
        || instruction.is_some()
        || active.is_some()
        || schedule.is_some();
    if !has_update {
        return Ok(plan_error(
            "At least one routine update is required.".to_string(),
            false,
        ));
    }
    let mut plan = Map::new();
    plan.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    plan.insert("routineId".to_string(), Value::String(routine_id));
    for (key, value) in policies {
        plan.insert(key.to_string(), value);
    }
    if let Some(run_in) = run_place {
        plan.insert("runIn".to_string(), Value::String(run_in));
    }
    if let Some(check_script) = check_script {
        plan.insert("checkScript".to_string(), check_script);
    }
    if let Some(name) = name {
        plan.insert("name".to_string(), Value::String(name));
    }
    if let Some(instruction) = instruction {
        plan.insert("instruction".to_string(), Value::String(instruction));
    }
    if let Some(active) = active {
        plan.insert("active".to_string(), Value::Bool(active));
    }
    if let Some(schedule) = schedule {
        plan.insert("schedule".to_string(), schedule);
    }
    Ok(json!({"i": Value::Object(plan)}))
}

fn tool_webhook_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let mode = text_field(input, "m")?;
    let args = object_field(input, "a")?;
    let existing = array_field(input, "x")?;
    if mode == "create" {
        let active = match active_from_args(args) {
            Ok(value) => value,
            Err(message) => return Ok(plan_error(message, false)),
        };
        let timezone = match args.get("timezone") {
            Some(value) => match tool_string(
                Some(value),
                "timezone",
                ROUTINE_IDENTIFIER_LIMIT,
                "A routine timezone is required.",
            ) {
                Ok(value) => value,
                Err(message) => return Ok(plan_error(message, false)),
            },
            None => text_field(input, "z")?.to_string(),
        };
        let name = match tool_string(
            args.get("name"),
            "name",
            ROUTINE_NAME_LIMIT,
            "A routine name is required.",
        ) {
            Ok(value) => value,
            Err(message) => return Ok(plan_error(message, false)),
        };
        if let Some(message) = free_name_error(existing, &name, "Choose another name.") {
            return Ok(plan_error(message, false));
        }
        let policies = match policies_from_args(args) {
            Ok(value) => value,
            Err(message) => return Ok(plan_error(message, false)),
        };
        let instruction = match tool_string(
            args.get("instruction"),
            "instruction",
            ROUTINE_INSTRUCTION_LIMIT,
            "A routine instruction is required.",
        ) {
            Ok(value) => value,
            Err(message) => return Ok(plan_error(message, false)),
        };
        let run_place = match run_place_from_args(args) {
            Ok(value) => value,
            Err(message) => return Ok(plan_error(message, false)),
        };
        let agent_id = text_field(input, "g")?;
        let mut fields = Map::new();
        fields.insert("agentId".to_string(), Value::String(agent_id.to_string()));
        fields.insert("name".to_string(), Value::String(name));
        fields.insert("instruction".to_string(), Value::String(instruction));
        fields.insert("active".to_string(), Value::Bool(active));
        fields.insert("timezone".to_string(), Value::String(timezone));
        for (key, value) in policies {
            fields.insert(key.to_string(), value);
        }
        if let Some(run_in) = run_place {
            fields.insert("runIn".to_string(), Value::String(run_in));
        }
        return Ok(json!({"f": Value::Object(fields)}));
    }
    if mode != "update" {
        return Err(invalid());
    }
    let current = object_field(input, "c")?;
    let active = if args.contains_key("active") {
        match active_from_args(args) {
            Ok(value) => value,
            Err(message) => return Ok(plan_error(message, false)),
        }
    } else {
        match current.get("a").and_then(Value::as_bool) {
            Some(value) => value,
            None => return Err(invalid()),
        }
    };
    let current_name = text_field(current, "n")?.to_string();
    let name = match args.get("name") {
        Some(value) => match tool_string(
            Some(value),
            "name",
            ROUTINE_NAME_LIMIT,
            "A routine name is required.",
        ) {
            Ok(value) => value,
            Err(message) => return Ok(plan_error(message, false)),
        },
        None => current_name.clone(),
    };
    if js_trim_lower(&name) != js_trim_lower(&current_name)
        && let Some(message) = free_name_error(existing, &name, "Choose another name.")
    {
        return Ok(plan_error(message, false));
    }
    let policies = match policies_from_args(args) {
        Ok(value) => value,
        Err(message) => return Ok(plan_error(message, false)),
    };
    let instruction = match args.get("instruction") {
        Some(value) => match tool_string(
            Some(value),
            "instruction",
            ROUTINE_INSTRUCTION_LIMIT,
            "A routine instruction is required.",
        ) {
            Ok(value) => value,
            Err(message) => return Ok(plan_error(message, false)),
        },
        None => text_field(current, "i")?.to_string(),
    };
    let run_place = match run_place_from_args(args) {
        Ok(value) => value,
        Err(message) => return Ok(plan_error(message, false)),
    };
    let routine_id = text_field(input, "r")?;
    let agent_id = text_field(input, "g")?;
    let timezone = text_field(input, "z")?;
    let mut fields = Map::new();
    fields.insert(
        "routineId".to_string(),
        Value::String(routine_id.to_string()),
    );
    fields.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    fields.insert("name".to_string(), Value::String(name));
    fields.insert("instruction".to_string(), Value::String(instruction));
    fields.insert("active".to_string(), Value::Bool(active));
    fields.insert("timezone".to_string(), Value::String(timezone.to_string()));
    for (key, value) in policies {
        fields.insert(key.to_string(), value);
    }
    if let Some(run_in) = run_place {
        fields.insert("runIn".to_string(), Value::String(run_in));
    }
    Ok(json!({"f": Value::Object(fields)}))
}

fn webhook_tool_message(input: &Map<String, Value>) -> Result<Value, String> {
    let mode = text_field(input, "m")?;
    let message = if mode == "unavailable" {
        "This server cannot create webhook routines."
    } else if mode == "person" {
        "Only a person's message, in your OpenBot chat or a thread they opened, can create, change or delete a webhook routine. Ask the user to request it there."
    } else {
        return Err(invalid());
    };
    text_value(message)
}

fn webhook_routine_message(input: &Map<String, Value>) -> Result<Value, String> {
    let mode = text_field(input, "m")?;
    let routine_id = text_field(input, "r")?;
    let message = match mode {
        "update" => {
            format!("Routine {routine_id} is a webhook routine. Use update_webhook_routine.")
        }
        "test" => format!(
            "Routine {routine_id} is a webhook routine. Only the user tests it, in Routines settings. Tell the user to do it there."
        ),
        "missing" => format!(
            "No webhook routine has routineId {routine_id}. The webhookRoutines of list_routines show their ids."
        ),
        _ => return Err(invalid()),
    };
    text_value(message)
}

fn run_message(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(json!({
        "id": text_field(input, "i")?,
        "author": "system",
        "source": "system",
        "text": text_field(input, "x")?,
        "createdAt": text_field(input, "a")?,
        "status": "completed",
        "itemType": text_field(input, "y")?
    }))
}

fn routine_message(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert(
        "id".to_string(),
        Value::String(text_field(input, "i")?.to_string()),
    );
    if let Some(turn_id) = input.get("t").and_then(Value::as_str) {
        out.insert("turnId".to_string(), Value::String(turn_id.to_string()));
    }
    out.insert("author".to_string(), Value::String("system".to_string()));
    out.insert("source".to_string(), Value::String("system".to_string()));
    out.insert(
        "text".to_string(),
        Value::String(text_field(input, "x")?.to_string()),
    );
    out.insert(
        "createdAt".to_string(),
        Value::String(text_field(input, "a")?.to_string()),
    );
    out.insert("status".to_string(), Value::String("completed".to_string()));
    out.insert(
        "itemType".to_string(),
        Value::String(text_field(input, "y")?.to_string()),
    );
    Ok(Value::Object(out))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "routineScheduler.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, SchedulerState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "routineScheduler.drop" {
        let instance = input
            .get("instance")
            .and_then(Value::as_u64)
            .ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "routineScheduler.due" | "routineScheduler.dueAction" => due_action(state, input)?,
        "routineScheduler.recurringAction" => recurring_action(input)?,
        "routineScheduler.skr" | "routineScheduler.skippedReport" => skipped_report(input)?,
        "routineScheduler.dh" | "routineScheduler.deletionAgentHas" => Value::Bool(
            state
                .deletion_agents
                .contains_key(text_field(input, "agentId")?),
        ),
        "routineScheduler.dla" | "routineScheduler.deletionAgentAdd" => {
            state
                .deletion_agents
                .insert(text_field(input, "agentId")?.to_string(), true);
            Value::Null
        }
        "routineScheduler.dld" | "routineScheduler.deletionAgentDelete" => {
            state
                .deletion_agents
                .shift_remove(text_field(input, "agentId")?);
            Value::Null
        }
        "routineScheduler.tzs" | "routineScheduler.deliveryTimezoneSet" => {
            let delivery_id = text_field(input, "deliveryId")?.to_string();
            let timezone = text_field(input, "timezone")?.to_string();
            let limit = input
                .get("limit")
                .and_then(Value::as_i64)
                .ok_or_else(invalid)?;
            state.delivery_timezones.insert(delivery_id, timezone);
            if state.delivery_timezones.len() as i64 > limit {
                state.delivery_timezones.shift_remove_index(0);
            }
            Value::Null
        }
        "routineScheduler.deliveryTimezoneGet" => state
            .delivery_timezones
            .get(text_field(input, "deliveryId")?)
            .map_or(Value::Null, |timezone| Value::String(timezone.clone())),
        "routineScheduler.deliveryTimezoneKeys" => Value::Array(
            state
                .delivery_timezones
                .keys()
                .cloned()
                .map(Value::String)
                .collect(),
        ),
        "routineScheduler.checkingRoutineHas" => {
            Value::Bool(state.checking_routines.contains_key(&checking_key(input)?))
        }
        "routineScheduler.cka" | "routineScheduler.checkingRoutineAdd" => {
            state.checking_routines.insert(checking_key(input)?, true);
            Value::Null
        }
        "routineScheduler.ckd" | "routineScheduler.checkingRoutineDelete" => {
            state.checking_routines.shift_remove(&checking_key(input)?);
            Value::Null
        }
        "routineScheduler.tsz" => turn_sender_timezone(state, input)?,
        "routineScheduler.rtf" => runs_too_far_apart_for_long_cache(input)?,
        "routineScheduler.har" => has_active_runs(input)?,
        "routineScheduler.qr" => quiet_run(input)?,
        "routineScheduler.rar" => retries_after_restart(input)?,
        "routineScheduler.lrv" => last_run_view(input)?,
        "routineScheduler.eni" => enqueue_input(input)?,
        "routineScheduler.csa" => check_script_action(input)?,
        "routineScheduler.inp" => interrupt_plan(input)?,
        "routineScheduler.ird" => interaction_retry_decision(input)?,
        "routineScheduler.rcd" => runs_to_cancel_on_deletion(input)?,
        "routineScheduler.rco" => recurring_outcome(input)?,
        "routineScheduler.ts" => tool_start(input)?,
        "routineScheduler.tlp" => tool_list_plan(input)?,
        "routineScheduler.trid" => tool_routine_id(input)?,
        "routineScheduler.trm" => tool_routine_missing(input)?,
        "routineScheduler.tcp" => tool_create_plan(input)?,
        "routineScheduler.tup" => tool_update_plan(input)?,
        "routineScheduler.twp" => tool_webhook_plan(input)?,
        "routineScheduler.wtm" => webhook_tool_message(input)?,
        "routineScheduler.wrm" => webhook_routine_message(input)?,
        "routineScheduler.rmsg" => run_message(input)?,
        "routineScheduler.cmsg" => routine_message(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
