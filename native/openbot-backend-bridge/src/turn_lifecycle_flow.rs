use indexmap::{IndexMap, IndexSet};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, FlowState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

const IMAGE_LIMIT_CHAT_LIMIT: i64 = 256;
const NO_RESULT_STEP_LIMIT: usize = 6;
const SELF_STARTED_ORIGIN_LIMIT: usize = 4096;
const REQUEST_SEARCH_TURN_LIMIT: usize = 64;
const HANDOFF_COMPACTION_LIMIT: i64 = 3;
const HANDOFF_PROGRESS_TOOL_CALLS: i64 = 3;
const FAILOVER_CAUSES: &[&str] = &[
    "billing",
    "usage_limit",
    "provider_unavailable",
    "rate_limit",
    "authentication",
    "network",
    "timeout",
    "empty_answer",
    "model_not_found",
    "invalid_request",
    "provider_internal_error",
];
const CONTINUE_CAUSES: &[&str] = &[
    "authentication",
    "billing",
    "provider_unavailable",
    "rate_limit",
    "network",
    "timeout",
];
const TEMPORARY_REQUEST_CAUSES: &[&str] = &[
    "stalled",
    "timeout",
    "network",
    "provider_unavailable",
    "rate_limit",
    "empty_answer",
];
const POOL_PASS_OVER_CAUSES: &[&str] = &[
    "usage_limit",
    "provider_unavailable",
    "authentication",
    "model_not_found",
];

#[derive(Default)]
struct FlowState {
    failover_retries: IndexMap<String, IndexSet<String>>,
    empty_answer_retries: IndexSet<String>,
    refused_retries: IndexSet<String>,
    retry_attempts: IndexMap<String, u32>,
    quiet_classifications: IndexMap<String, Value>,
    step_folds: IndexMap<String, Value>,
    usage_totals: IndexMap<String, Value>,
    plan_states: IndexMap<String, Value>,
    compaction_states: IndexMap<String, Value>,
    steer_states: IndexMap<String, Value>,
    completion_states: IndexMap<String, Value>,
    attention_states: IndexMap<String, Value>,
    cancelled_turns: IndexSet<String>,
    image_limit_chats: IndexMap<String, Option<String>>,
    held_quiet_answers: IndexMap<String, IndexMap<String, Value>>,
    last_results: IndexMap<String, Value>,
    self_started_origins: IndexMap<String, Vec<String>>,
    last_event_at: IndexMap<String, f64>,
    ended_turns: IndexSet<String>,
}

impl FlowState {
    fn new() -> Self {
        Self::default()
    }
}

fn instances() -> Result<MutexGuard<'static, HashMap<u64, FlowState>>, String> {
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

trait FlowRecord {
    fn field(&self, key: &str) -> Option<&Value>;
}

impl FlowRecord for Map<String, Value> {
    fn field(&self, key: &str) -> Option<&Value> {
        self.get(key)
    }
}

impl FlowRecord for Value {
    fn field(&self, key: &str) -> Option<&Value> {
        self.get(key)
    }
}

fn flag<R: FlowRecord + ?Sized>(input: &R, key: &str) -> bool {
    input.field(key).and_then(Value::as_bool).unwrap_or(false)
}

fn text<'a, R: FlowRecord + ?Sized>(input: &'a R, key: &str) -> Option<&'a str> {
    input.field(key).and_then(Value::as_str)
}

fn text_or<'a, R: FlowRecord + ?Sized>(input: &'a R, key: &str, fallback: &'a str) -> &'a str {
    text(input, key).unwrap_or(fallback)
}

fn number<R: FlowRecord + ?Sized>(input: &R, key: &str) -> Option<f64> {
    input.field(key).and_then(Value::as_f64)
}

fn integer<R: FlowRecord + ?Sized>(input: &R, key: &str) -> Option<i64> {
    input.field(key).and_then(Value::as_i64)
}

fn string_list<R: FlowRecord + ?Sized>(input: &R, key: &str) -> Vec<String> {
    input
        .field(key)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default()
}

fn value_list<'a, R: FlowRecord + ?Sized>(input: &'a R, key: &str) -> &'a [Value] {
    input.field(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn string_or_null(value: Option<&str>) -> Value {
    value.map(|item| Value::String(item.to_string())).unwrap_or(Value::Null)
}

fn number_or_null(value: Option<f64>) -> Value {
    value.map(Value::from).unwrap_or(Value::Null)
}

fn instance_of(input: &Map<String, Value>) -> Result<u64, String> {
    input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)
}

fn with_state<T>(
    request: &Value,
    run: impl FnOnce(&mut FlowState) -> Result<T, String>,
) -> Result<Value, String>
where
    T: Into<Value>,
{
    let input = object(request)?;
    let instance = instance_of(input)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    value_result(run(state)?.into())
}

fn create_state() -> Result<Value, String> {
    let id = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
    let mut guard = instances()?;
    guard.insert(id, FlowState::new());
    value_result(json!({ "instance": id }))
}

fn drop_state(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let instance = instance_of(input)?;
    let mut guard = instances()?;
    guard.remove(&instance).ok_or_else(invalid)?;
    value_result(Value::Null)
}

fn cs_trim(value: &str) -> &str {
    value.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}')
}

fn has_text(value: Option<&str>) -> bool {
    value.is_some_and(|text| !cs_trim(text).is_empty())
}

fn retry_reset(request: &Value) -> Result<Value, String> {
    with_state(request, |state| {
        state.failover_retries.clear();
        state.empty_answer_retries.clear();
        state.refused_retries.clear();
        state.retry_attempts.clear();
        Ok(Value::Null)
    })
}

fn retry_clear_delivery(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let delivery_id = text_or(input, "deliveryId", "").to_string();
    with_state(request, |state| {
        state.failover_retries.shift_remove(&delivery_id);
        state.empty_answer_retries.shift_remove(&delivery_id);
        state.refused_retries.shift_remove(&delivery_id);
        state.retry_attempts.shift_remove(&delivery_id);
        Ok(Value::Null)
    })
}

fn retry_refused_add(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let ids = string_list(input, "deliveryIds");
    with_state(request, |state| {
        for id in ids {
            state.refused_retries.insert(id);
        }
        Ok(Value::Null)
    })
}

fn retry_empty_answer_has(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let delivery_id = text_or(input, "deliveryId", "").to_string();
    with_state(request, |state| Ok(Value::Bool(state.empty_answer_retries.contains(&delivery_id))))
}

fn retry_failover_all_clear(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let failed_key = text_or(input, "failedKey", "").to_string();
    let ids = string_list(input, "deliveryIds");
    with_state(request, |state| {
        let clear = ids.iter().all(|id| {
            state
                .failover_retries
                .get(id)
                .is_none_or(|keys| !keys.contains(&failed_key))
        });
        Ok(Value::Bool(clear))
    })
}

fn retry_failover_any(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let failed_key = text_or(input, "failedKey", "").to_string();
    let ids = string_list(input, "deliveryIds");
    with_state(request, |state| {
        let any = ids.iter().any(|id| {
            state
                .failover_retries
                .get(id)
                .is_some_and(|keys| keys.contains(&failed_key))
        });
        Ok(Value::Bool(any))
    })
}

fn retry_failover_mark(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let entries = value_list(input, "entries");
    with_state(request, |state| {
        for entry in entries {
            let delivery_id = entry.get("deliveryId").and_then(Value::as_str).unwrap_or("");
            let failed_key = entry.get("failedKey").and_then(Value::as_str).unwrap_or("");
            if delivery_id.is_empty() || failed_key.is_empty() {
                continue;
            }
            let keys = state
                .failover_retries
                .entry(delivery_id.to_string())
                .or_default();
            keys.insert(failed_key.to_string());
            let empty_answer = entry.get("causeCode").and_then(Value::as_str) == Some("empty_answer")
                && entry.get("channelTask").and_then(Value::as_bool) != Some(true)
                && entry.get("teammateReply").and_then(Value::as_bool) == Some(true);
            if empty_answer {
                state.empty_answer_retries.insert(delivery_id.to_string());
            } else {
                state.empty_answer_retries.shift_remove(delivery_id);
            }
        }
        Ok(Value::Null)
    })
}

fn retry_refused_has(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let delivery_id = text_or(input, "deliveryId", "").to_string();
    with_state(request, |state| Ok(Value::Bool(state.refused_retries.contains(&delivery_id))))
}

fn retry_refused_all_clear(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let ids = string_list(input, "deliveryIds");
    with_state(request, |state| {
        Ok(Value::Bool(ids.iter().all(|id| !state.refused_retries.contains(id))))
    })
}

fn failure_flags(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let reset_delay = input.get("resetDelayMs").cloned().unwrap_or(Value::Null);
    let quiet = flag(input, "quiet");
    let is_balance = flag(input, "isBalance");
    let cause_code = text_or(input, "causeCode", "");
    let provider = text_or(input, "provider", "");
    let is_gemini_license = flag(input, "isGeminiLicense");
    let reset_is_null = reset_delay.is_null();
    let refused = cause_code == "authentication";
    let not_offered = cause_code == "model_not_found" && provider == "claude";
    let spent = quiet && reset_is_null && is_balance;
    let unlicensed = is_gemini_license;
    let usage_limit = cause_code == "usage_limit";
    Ok(json!({
        "resetDelayMs": reset_delay,
        "spent": spent,
        "refused": refused,
        "notOffered": not_offered,
        "unlicensed": unlicensed,
        "usageLimit": usage_limit
    }))
}

fn provider_retried_notice(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let attempts = integer(input, "attempts").unwrap_or(0);
    let at_capacity = flag(input, "atCapacity");
    let compacts = flag(input, "compacts");
    let percent = number(input, "percent");
    let kind = if at_capacity {
        "capacity"
    } else if compacts && percent.is_some() {
        "large"
    } else {
        "retry"
    };
    Ok(json!({
        "kind": kind,
        "attempts": attempts,
        "percent": percent
    }))
}

fn model_at_capacity(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let info = text(input, "errorInfo");
    let details = text(input, "details");
    let at_capacity = info == Some("serverOverloaded")
        || details.is_some_and(|value| contains_model_at_capacity(value));
    Ok(json!({ "atCapacity": at_capacity }))
}

fn contains_model_at_capacity(text: &str) -> bool {
    let lower = text.to_lowercase();
    let haystack: Vec<char> = lower.chars().collect();
    let needle: Vec<char> = "model is at capacity".chars().collect();
    if needle.len() > haystack.len() {
        return false;
    }
    for start in 0..=(haystack.len() - needle.len()) {
        if haystack[start..start + needle.len()] != needle[..] {
            continue;
        }
        let left_ok = start == 0 || !is_word_char(haystack[start - 1]);
        let end = start + needle.len();
        let right_ok = end == haystack.len() || !is_word_char(haystack[end]);
        if left_ok && right_ok {
            return true;
        }
    }
    false
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn capacity_backup_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let running = flag(input, "runningPresent");
    let has_failed_key = flag(input, "hasFailedKey");
    let failed_key = text(input, "failedKey");
    let delivery_ids = string_list(input, "deliveryIds");
    let limited = flag(input, "limited");
    let failover = flag(input, "failover");
    let observed_compaction = flag(input, "observedCompaction");
    let compaction_turn = flag(input, "compactionTurn");
    let channel_task = flag(input, "channelTask");
    let turn_stopped = flag(input, "turnStopped");
    let may_fail_over = flag(input, "mayFailOver");
    let allow = running
        && has_failed_key
        && !delivery_ids.is_empty()
        && !limited
        && !failover
        && !observed_compaction
        && !compaction_turn
        && !channel_task
        && !turn_stopped
        && may_fail_over;
    if !allow {
        return Ok(json!({ "proceed": false }));
    }
    let failed_key = failed_key.unwrap_or("").to_string();
    let guard = instances()?;
    let instance = instance_of(input)?;
    let state = guard.get(&instance).ok_or_else(invalid)?;
    let retried = delivery_ids.iter().any(|id| {
        state
            .failover_retries
            .get(id)
            .is_some_and(|keys| keys.contains(&failed_key))
    });
    Ok(json!({ "proceed": !retried }))
}

fn cause_categories(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let cause = text_or(input, "causeCode", "");
    Ok(json!({
        "continue": CONTINUE_CAUSES.contains(&cause),
        "temporary": TEMPORARY_REQUEST_CAUSES.contains(&cause),
        "poolPassOver": POOL_PASS_OVER_CAUSES.contains(&cause),
        "failover": FAILOVER_CAUSES.contains(&cause)
    }))
}

fn json_string(value: Option<&Value>, key: &str) -> Option<String> {
    value
        .and_then(Value::as_object)
        .and_then(|record| record.get(key))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn json_flag(value: Option<&Value>, key: &str) -> bool {
    value
        .and_then(Value::as_object)
        .and_then(|record| record.get(key))
        .and_then(Value::as_bool)
        == Some(true)
}

fn diagnostic_flags(message: &str) -> Value {
    openbot_provider_diagnostics::run(json!({
        "op": "classify2",
        "message": message,
    }))
    .unwrap_or(Value::Null)
}

fn diagnostic_flag(diagnostics: &Value, key: &str) -> bool {
    diagnostics.get(key).and_then(Value::as_bool) == Some(true)
}

fn codex_flags(message: &str, provider: Option<&str>, error_info: Option<&str>) -> Value {
    openbot_thread_items::run(json!({
        "op": "codexFlags",
        "isAppServer": false,
        "code": null,
        "message": message,
        "dataType": null,
        "provider": provider,
        "errorInfo": error_info,
    }))
    .unwrap_or(Value::Null)
}

fn reset_delay_ms(message: &str, now: f64) -> Option<f64> {
    if !now.is_finite() {
        return None;
    }
    let result = openbot_provider_diagnostics::run(json!({
        "op": "resetDelay",
        "message": message,
        "nowMs": now.trunc() as i64,
    }))
    .ok()?;
    result.get("delayMs").and_then(Value::as_f64)
}

fn contains_phrase_ci(text: &str, phrase: &str) -> bool {
    let haystack: Vec<char> = text.to_lowercase().chars().collect();
    let needle: Vec<char> = phrase.to_lowercase().chars().collect();
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    for start in 0..=(haystack.len() - needle.len()) {
        if haystack[start..start + needle.len()] != needle[..] {
            continue;
        }
        let left_ok = start == 0 || !is_word_char(haystack[start - 1]);
        let end = start + needle.len();
        let right_ok = end == haystack.len() || !is_word_char(haystack[end]);
        if left_ok && right_ok {
            return true;
        }
    }
    false
}

fn is_cut_off_answer(message: &str) -> bool {
    let needle = "Incomplete response returned, reason: ";
    let mut rest = message;
    while let Some(index) = rest.find(needle) {
        let absolute = message.len() - rest.len() + index;
        let left_ok = absolute == 0
            || !message[..absolute]
                .chars()
                .next_back()
                .is_some_and(is_word_char);
        let after = &rest[index + needle.len()..];
        let content_filter = after.starts_with("content_filter")
            && after["content_filter".len()..]
                .chars()
                .next()
                .is_none_or(|ch| !is_word_char(ch));
        if left_ok && !content_filter {
            return true;
        }
        rest = &rest[index + 1..];
    }
    false
}

fn error_notification_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let method = text_or(input, "method", "").to_string();
    let provider = text_or(input, "provider", "").to_string();
    let cause = text_or(input, "causeCode", "").to_string();
    let agent = text(input, "agentId").map(str::to_string);
    let agent_present = agent.is_some();
    let agent_truthy = agent.as_deref().is_some_and(|value| !value.is_empty());
    let thread = text(input, "threadId").map(str::to_string);
    let thread_truthy = thread.as_deref().is_some_and(|value| !value.is_empty());
    let params = input.get("params");
    let error_value = params.and_then(|value| value.get("error"));
    let error_info = json_string(error_value, "codexErrorInfo");
    let message = json_string(params, "message")
        .or_else(|| json_string(error_value, "message"))
        .unwrap_or_default();
    let error_turn_id = json_string(params, "turnId");
    let turn_present = error_turn_id.is_some();
    let turn_truthy = error_turn_id.as_deref().is_some_and(|value| !value.is_empty());
    let running = flag(input, "runningHasTurn");
    let limited_has = flag(input, "limitedHas");
    let reports_usage = flag(input, "rpu");
    let diagnostics = diagnostic_flags(&message);
    let error_empty = method == "error" && cause == "empty_answer";
    let account_settings_failure = method == "error"
        && provider == "codex"
        && diagnostic_flag(&diagnostics, "codexAccountSettings");
    let answer_cut_off = method == "error" && is_cut_off_answer(&message);
    let usage_limit_diagnostic = diagnostic_flag(&diagnostics, "usageLimit");
    let plan_limit_diagnostic = diagnostic_flag(&diagnostics, "planLimit");
    let balance_diagnostic = diagnostic_flag(&diagnostics, "balance");
    let workspace_credits = diagnostic_flag(&diagnostics, "workspaceCredits");
    let plan_limit_candidate = plan_limit_diagnostic
        || (error_info.as_deref() == Some("usageLimitExceeded") && !balance_diagnostic);
    let warning_flags = if method == "warning" {
        codex_flags(&message, Some(""), Some(""))
    } else {
        Value::Null
    };
    let non_actionable_warning = method == "warning"
        && (warning_flags.get("warning").and_then(Value::as_bool) == Some(true)
            || (provider == "codex"
                && warning_flags.get("liveSearchFallback").and_then(Value::as_bool) == Some(true)));
    let context_overflow = method == "error"
        && error_turn_id.as_deref().is_some_and(|value| !value.is_empty())
        && running
        && codex_flags(&message, Some(&provider), error_info.as_deref())
            .get("contextOverflow")
            .and_then(Value::as_bool)
            == Some(true);
    let refused_session = flag(input, "rfs");
    let refused_gemini = provider == "antigravity"
        && contains_phrase_ci(&message, "request had invalid authentication credentials");
    let now = number(input, "now").unwrap_or(0.0);
    let reset_delay = if plan_limit_candidate
        && method == "error"
        && !error_turn_id.as_deref().unwrap_or("").is_empty()
        && running
    {
        if reports_usage && provider != "antigravity" {
            None
        } else {
            reset_delay_ms(&message, now)
        }
    } else {
        None
    };
    let mut plan = Map::new();
    plan.insert("action".to_string(), Value::String(String::new()));
    plan.insert("log".to_string(), Value::Null);
    plan.insert("logKind".to_string(), Value::Null);
    plan.insert("asl".to_string(), Value::Bool(false));
    plan.insert("ste".to_string(), Value::Bool(false));
    plan.insert("rta".to_string(), Value::Null);
    plan.insert("obs".to_string(), Value::Null);
    plan.insert("afs".to_string(), Value::Bool(false));
    plan.insert("safetyBlocked".to_string(), Value::Bool(false));
    plan.insert("slb".to_string(), Value::Bool(false));
    plan.insert("slp".to_string(), Value::Bool(false));
    plan.insert("lpv".to_string(), Value::Null);
    plan.insert("umf".to_string(), Value::Bool(false));
    plan.insert("ufl".to_string(), Value::Bool(false));
    plan.insert("uee".to_string(), Value::Bool(false));
    plan.insert("uti".to_string(), Value::Null);
    plan.insert("pmf".to_string(), Value::Bool(false));
    plan.insert("cms".to_string(), Value::Null);
    plan.insert(
        "answerCutOffHeld".to_string(),
        Value::Bool(flag(input, "compactionFailureExists")),
    );
    plan.insert("acu".to_string(), Value::Bool(false));
    plan.insert("bck".to_string(), Value::Bool(false));
    plan.insert(
        "asf".to_string(),
        Value::Bool(account_settings_failure),
    );
    let finish = |plan: &mut Map<String, Value>, action: &str| -> Value {
        plan.insert("action".to_string(), Value::String(action.to_string()));
        Value::Object(plan.clone())
    };
    if non_actionable_warning {
        return Ok(finish(&mut plan, "ignoredWarning"));
    }
    if json_flag(params, "willRetry") {
        let details = json_string(error_value, "additionalDetails");
        let error_info_for_capacity = error_info.clone();
        let at_capacity = error_info_for_capacity.as_deref() == Some("serverOverloaded")
            || details
                .as_deref()
                .is_some_and(|value| contains_model_at_capacity(value));
        let capacity_message = if at_capacity {
            details.unwrap_or_else(|| message.clone())
        } else {
            String::new()
        };
        plan.insert(
            "cms".to_string(),
            if at_capacity {
                Value::String(capacity_message)
            } else {
                Value::Null
            },
        );
        return Ok(finish(&mut plan, "willRetry"));
    }
    if error_empty
        && agent_truthy
        && thread_truthy
        && turn_truthy
        && flag(input, "qnu")
    {
        plan.insert(
            "log".to_string(),
            Value::String("A quiet turn ended with no answer after its no-update call.".to_string()),
        );
        return Ok(finish(&mut plan, "quietEmpty"));
    }
    if error_empty
        && agent_truthy
        && turn_truthy
        && flag(input, "aou")
    {
        plan.insert(
            "log".to_string(),
            Value::String("A turn that answered its teammate requests ended with no text.".to_string()),
        );
        return Ok(finish(&mut plan, "quietEmpty"));
    }
    if error_empty && agent_truthy && turn_truthy && flag(input, "str") {
        plan.insert(
            "log".to_string(),
            Value::String("A turn for a task report ended quietly.".to_string()),
        );
        return Ok(finish(&mut plan, "quietEmpty"));
    }
    plan.insert(
        "asl".to_string(),
        Value::Bool(account_settings_failure),
    );
    if method == "error" && turn_truthy && running {
        plan.insert("ste".to_string(), Value::Bool(true));
        let retry_attempts = params
            .and_then(Value::as_object)
            .and_then(|record| record.get("retryAttempts").or_else(|| record.get("rta")))
            .and_then(Value::as_f64);
        if let Some(attempts) = retry_attempts
            && attempts > 0.0
        {
            plan.insert("rta".to_string(), Value::from(attempts.round() as i64));
        }
        if cause == "stalled" || json_string(params, "stoppedBy").as_deref() == Some("openbot") {
            plan.insert(
                "obs".to_string(),
                Value::String(
                    if cause == "turn_limit" {
                        "toolLoop"
                    } else {
                        "stalled"
                    }
                    .to_string(),
                ),
            );
        }
        plan.insert(
            "afs".to_string(),
            Value::Bool(json_flag(params, "freshSession")),
        );
        if context_overflow && !flag(input, "cte") {
            return Ok(finish(&mut plan, "contextFull"));
        }
        if refused_session {
            return Ok(finish(&mut plan, "return"));
        }
        let safety = (provider == "codex"
            && matches!(
                error_info.as_deref(),
                Some("cyberPolicy") | Some("misalignmentPolicyViolation")
            ))
            || (provider == "claude" && json_flag(params, "contentBlocked"));
        if safety {
            plan.insert("safetyBlocked".to_string(), Value::Bool(true));
            return Ok(finish(&mut plan, "return"));
        }
    }
    let backup_ready = number(input, "bra");
    let set_limited_backup = method == "error"
        && cause == "rate_limit"
        && agent_truthy
        && turn_present
        && running
        && !limited_has
        && backup_ready.is_some();
    plan.insert(
        "slb".to_string(),
        Value::Bool(set_limited_backup),
    );
    let limited_now = limited_has || set_limited_backup;
    let excluding_provider = matches!(
        provider.as_str(),
        "antigravity" | "cursor" | "opencode" | "kimi"
    );
    let usage_condition = error_info.as_deref() == Some("usageLimitExceeded")
        || (usage_limit_diagnostic && ((!excluding_provider && reports_usage) || plan_limit_diagnostic))
        || (turn_present && limited_now);
    if usage_condition {
        let set_limited_plan = plan_limit_candidate && method == "error" && turn_truthy && running;
        let limited_after_plan = limited_now || set_limited_plan;
        plan.insert(
            "slp".to_string(),
            Value::Bool(set_limited_plan),
        );
        if set_limited_plan {
            let named_reset = reset_delay.map(|delay| {
                ((now + delay + 60_000.0) / 1_000.0).ceil() as i64
            });
            let existing = input
                .get("lme")
                .filter(|value| value.is_number())
                .cloned();
            if let Some(value) = existing {
                plan.insert("lpv".to_string(), value);
            } else if let Some(value) = named_reset {
                plan.insert("lpv".to_string(), Value::from(value));
            }
        }
        let mark_failed = method == "error"
            && provider == "codex"
            && error_info.as_deref() == Some("usageLimitExceeded")
            && !plan_limit_candidate
            && workspace_credits
            && agent_truthy
            && turn_present
            && running
            && flag(input, "pma");
        plan.insert("umf".to_string(), Value::Bool(mark_failed));
        let failover = method == "error"
            && agent_truthy
            && turn_present
            && running
            && !limited_after_plan
            && flag(input, "mhe");
        plan.insert("ufl".to_string(), Value::Bool(failover));
        let held = plan_limit_candidate || (turn_present && limited_after_plan);
        let task_id = text(input, "taskId").map(str::to_string);
        let usage_task_id = if held { None } else { task_id };
        plan.insert(
            "uti".to_string(),
            usage_task_id
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        let emit_error = usage_task_id.is_none()
            && !held
            && method == "error"
            && agent_truthy
            && turn_present
            && running;
        plan.insert("uee".to_string(), Value::Bool(emit_error));
        plan.insert("bck".to_string(), Value::Bool(false));
        return Ok(finish(&mut plan, "usage"));
    }
    if method == "error"
        && agent_truthy
        && thread_truthy
        && turn_present
        && running
        && flag(input, "ocm")
        && matches!(cause.as_str(), "network" | "timeout")
        && !(flag(input, "raf") && flag(input, "mayFailOver"))
    {
        return Ok(finish(&mut plan, "compactionFailed"));
    }
    if method == "error"
        && agent_truthy
        && turn_present
        && running
        && ((provider == "claude" && cause == "provider_exited") || answer_cut_off)
    {
        plan.insert(
            "acu".to_string(),
            Value::Bool(answer_cut_off),
        );
        return Ok(finish(&mut plan, "answerCutOff"));
    }
    let pool_mark = method == "error"
        && agent_truthy
        && turn_present
        && running
        && POOL_PASS_OVER_CAUSES.contains(&cause.as_str())
        && !refused_gemini
        && ((cause == "authentication" && flag(input, "mayFailOver"))
            || flag(input, "pha"));
    plan.insert("pmf".to_string(), Value::Bool(pool_mark));
    let failover = method == "error"
        && agent_truthy
        && turn_present
        && running
        && FAILOVER_CAUSES.contains(&cause.as_str())
        && ((cause == "empty_answer" && !flag(input, "cte"))
            || refused_gemini
            || flag(input, "mhe"));
    if failover {
        return Ok(finish(&mut plan, "failover"));
    }
    if method == "warning" && flag(input, "wnt") {
        return Ok(finish(&mut plan, "warningNoText"));
    }
    plan.insert(
        "bck".to_string(),
        Value::Bool(method == "error" && cause == "usage_limit" && agent_present),
    );
    Ok(finish(&mut plan, "final"))
}

fn hold_no_answer_early(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let blocked = !flag(input, "r")
        || flag(input, "bg")
        || flag(input, "cp")
        || flag(input, "te")
        || flag(input, "fo")
        || flag(input, "li")
        || flag(input, "ct")
        || flag(input, "ts");
    Ok(json!({ "proceed": !blocked }))
}

fn is_teammate_reply_value(item: &Value) -> bool {
    let sender_kind = item
        .get("sender")
        .and_then(|value| value.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let reply_to = item
        .get("replyToMessageId")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.is_empty());
    sender_kind == "agent" && reply_to
}

fn answered_request_id_value(item: &Value) -> Option<String> {
    let sender = item.get("sender");
    let sender_kind = sender.and_then(|value| value.get("kind")).and_then(Value::as_str).unwrap_or("");
    let expects_reply = item.get("expectsReply") == Some(&Value::Bool(true));
    let reply_to = item.get("replyToMessageId").and_then(Value::as_str).filter(|value| !value.is_empty())?;
    if sender_kind == "agent" && !expects_reply {
        Some(reply_to.to_string())
    } else {
        None
    }
}

fn hold_no_answer_skip(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let deliveries = value_list(input, "d");
    let plan = deliveries.iter().any(|item| flag(item, "p"));
    let quiet = !deliveries.is_empty() && deliveries.iter().all(|item| flag(item, "q"));
    Ok(json!({
        "skip": plan || quiet || (flag(input, "nu") && flag(input, "qr"))
    }))
}

fn hold_no_answer_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let deliveries = value_list(input, "d");
    let plan_answer = flag(input, "pa");
    let narration_ok = flag(input, "no");
    let no_update = flag(input, "nu");
    let results_after_answer = flag(input, "ra");
    let open_wait = flag(input, "ow");
    let all_teammate = !deliveries.is_empty() && deliveries.iter().all(is_teammate_reply_value);
    let awaits_teammate = flag(input, "at");
    let provider_checked = flag(input, "pc");
    let all_handled = !deliveries.is_empty() && deliveries.iter().all(|item| flag(item, "h"));
    let all_replays = !deliveries.is_empty()
        && deliveries.iter().all(|item| {
            flag(item, "rs") && flag(item, "ri") && answered_request_id_value(item).is_some()
        });
    let acted = flag(input, "act");
    let all_ends = !deliveries.is_empty() && deliveries.iter().all(|item| flag(item, "e"));
    let all_setup = !deliveries.is_empty() && deliveries.iter().all(|item| flag(item, "u"));
    let own_reports = flag(input, "ot");
    let channel_null = flag(input, "cn");
    let all_no_channel = !deliveries.is_empty() && deliveries.iter().all(|item| !flag(item, "ch"));
    let channel_task = flag(input, "ct");
    let result = |action: &str, log: Option<&str>, drop: bool, kind: Option<&str>| {
        json!({
            "action": action,
            "log": log,
            "drop": drop,
            "kind": kind
        })
    };
    if plan_answer {
        return Ok(result("returnFalse", None, false, None));
    }
    if channel_null && all_no_channel && narration_ok {
        return Ok(result(
            "narrationReturn",
            Some("A turn's last narration became its answer."),
            true,
            None,
        ));
    }
    if no_update && results_after_answer {
        return Ok(result(
            "returnFalse",
            Some("A turn for a teammate result that came after the answer ended quietly."),
            false,
            None,
        ));
    }
    if open_wait {
        return Ok(result(
            "returnFalse",
            Some("A turn that keeps a wait open ended with no answer."),
            false,
            None,
        ));
    }
    if all_teammate && awaits_teammate {
        return Ok(result(
            "dropReturn",
            Some("A turn for a teammate result ended with no answer while a teammate still works."),
            true,
            None,
        ));
    }
    if !provider_checked {
        return Ok(result("returnFalse", None, false, None));
    }
    if all_handled {
        return Ok(result(
            "dropReturn",
            Some("A turn for another teammate result to a handled request ended quietly."),
            true,
            None,
        ));
    }
    if all_replays {
        return Ok(result(
            "returnFalse",
            Some("A turn for a teammate result that a restart gave again ended quietly."),
            false,
            None,
        ));
    }
    if acted {
        return Ok(result("stepsReturn", None, false, None));
    }
    if all_ends {
        return Ok(result(
            "dropReturn",
            Some("A turn for a teammate's unasked message or its no-reply note ended with no reply."),
            true,
            None,
        ));
    }
    if all_setup {
        return Ok(result("returnFalse", None, false, None));
    }
    if own_reports {
        return Ok(result(
            "dropReturn",
            Some("A turn for a task report ended quietly."),
            true,
            None,
        ));
    }
    if channel_task && narration_ok {
        return Ok(result(
            "narrationReturn",
            Some("A channel turn's last narration became its answer."),
            true,
            None,
        ));
    }
    let kind = if channel_task {
        "channel"
    } else if all_teammate {
        "teammate"
    } else {
        "acp"
    };
    Ok(result(
        "emptyAnswer",
        Some("A turn ended with no answer."),
        false,
        Some(kind),
    ))
}

fn note_no_answer_after_steps_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let in_task = flag(input, "task");
    let notice_thread = flag(input, "thread");
    let eligible = flag(input, "eligible");
    let shows = flag(input, "shows");
    let reacted = flag(input, "reacted");
    let worked = flag(input, "worked");
    let action = if !notice_thread || !eligible || shows || (!worked && reacted) {
        "return"
    } else if in_task {
        "notice"
    } else {
        "hold"
    };
    Ok(json!({ "action": action }))
}

fn note_self_started_no_answer_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let action = if !flag(input, "unprompted")
        || !flag(input, "acted")
        || !flag(input, "providerChecked")
        || flag(input, "noUpdate")
        || flag(input, "continues")
        || flag(input, "routine")
        || !flag(input, "threadNotice")
    {
        "return"
    } else if flag(input, "hasPlanOutput") || flag(input, "awaitsTeammate") {
        "return"
    } else if flag(input, "narration") {
        "narration"
    } else {
        "afterLog"
    };
    Ok(json!({ "action": action }))
}

fn no_answer_after_narration_action(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let action = if flag(input, "narration") {
        "narration"
    } else {
        "log"
    };
    Ok(json!({ "action": action }))
}

fn note_self_started_after_narration(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let action = if flag(input, "taskThread") {
        "notice"
    } else {
        "show"
    };
    Ok(json!({ "action": action }))
}

fn quiet_routine_turn_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let count = integer(input, "n").unwrap_or(0);
    let execution = flag(input, "ex");
    let routine_thread = flag(input, "rt");
    let no_update = flag(input, "nu");
    let deliveries = value_list(input, "items");
    let thread_ok = !execution || routine_thread;
    let every_ok = deliveries.iter().all(|item| {
        flag(item, "ta")
            || flag(item, "q")
            || flag(item, "rq")
            || (no_update && flag(item, "c"))
    });
    Ok(Value::Bool(count > 0 && thread_ok && every_ok))
}

fn request_no_update_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    if flag(input, "channelRun") {
        let reported = flag(input, "reported");
        return Ok(json!({
            "result": if reported { "shown" } else { "quiet" },
            "arm": !reported,
            "addQuietChannel": true,
            "addNoUpdate": false
        }));
    }
    let deliveries_count = integer(input, "count").unwrap_or(0);
    let quiet = flag(input, "continues") || flag(input, "resultsAfterAnswer");
    if quiet {
        let reported = flag(input, "reported");
        return Ok(json!({
            "result": if reported { "shown" } else { "quiet" },
            "arm": !reported,
            "addQuietChannel": false,
            "addNoUpdate": true
        }));
    }
    if deliveries_count == 0 && flag(input, "unprompted") && flag(input, "continuesNonEmpty") {
        return Ok(json!({
            "result": "shown",
            "arm": false,
            "addQuietChannel": false,
            "addNoUpdate": false
        }));
    }
    if !flag(input, "someQuiet") {
        return Ok(json!({
            "result": null,
            "arm": false,
            "addQuietChannel": false,
            "addNoUpdate": false
        }));
    }
    if flag(input, "reported") {
        return Ok(json!({
            "result": "shown",
            "arm": false,
            "addQuietChannel": false,
            "addNoUpdate": true
        }));
    }
    if flag(input, "quietRoutine") {
        return Ok(json!({
            "result": "quiet",
            "arm": true,
            "addQuietChannel": false,
            "addNoUpdate": true
        }));
    }
    Ok(json!({
        "result": if flag(input, "quietRoutineAny") { "unanswered" } else { "shown" },
        "arm": false,
        "addQuietChannel": false,
        "addNoUpdate": true
    }))
}

fn quiet_after_no_update_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let result = if !flag(input, "running") || flag(input, "reported") {
        false
    } else if flag(input, "quietChannel") {
        true
    } else if !flag(input, "noUpdate") {
        false
    } else {
        flag(input, "continues") || flag(input, "quietRoutine") || flag(input, "resultsAfterAnswer")
    };
    Ok(Value::Bool(result))
}

fn no_reply_note() -> &'static str {
    "Status: no reply\nResult: OpenBot note, not written by this teammate: the teammate read your message and ended its turn without a reply. Do not send this message again.\nEvidence: none"
}

fn ends_without_reply_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let sender_kind = text_or(input, "sk", "");
    let expects_reply_false = flag(input, "ef");
    let reply_to = flag(input, "rt");
    let text_value = text_or(input, "tx", "");
    let channel_absent = flag(input, "ch");
    let teammate_request = flag(input, "tr");
    let first_request = flag(input, "fr");
    let is_no_reply = sender_kind == "agent"
        && expects_reply_false
        && reply_to
        && text_value == no_reply_note();
    let unasked = channel_absent && sender_kind == "agent" && teammate_request && first_request;
    Ok(Value::Bool(is_no_reply || unasked))
}

fn turn_completed_status(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let reported = text_or(input, "reported", "completed");
    let no_answer = flag(input, "noAnswer");
    let quiet_empty = flag(input, "qe");
    let quiet_stop = flag(input, "qs");
    let turn_error = flag(input, "te");
    let stalled = flag(input, "st");
    let moves = flag(input, "mv");
    let turn_stopped = flag(input, "ts");
    let quiet = (reported == "failed" && quiet_empty)
        || (reported == "interrupted" && quiet_stop);
    let interrupted_failure =
        reported == "interrupted" && (stalled || moves) && !turn_stopped;
    let status = if quiet && !turn_error {
        "completed"
    } else if interrupted_failure || no_answer {
        "failed"
    } else {
        reported
    };
    Ok(json!({ "status": status }))
}

fn plan_step_decision(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let previous_current = input.get("pc").cloned().unwrap_or(Value::Null);
    let plan_current = input.get("nc").cloned().unwrap_or(Value::Null);
    let previous_total = input.get("pt").cloned().unwrap_or(Value::Null);
    let plan_total = input.get("nt").cloned().unwrap_or(Value::Null);
    Ok(json!({
        "emitRuntime": previous_current != plan_current || previous_total != plan_total
    }))
}

fn steer_filter_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let ids = string_list(input, "reported");
    let steered = value_list(input, "steered");
    let selected: Vec<Value> = ids
        .into_iter()
        .enumerate()
        .filter(|(index, _)| steered.get(*index).and_then(Value::as_bool) == Some(true))
        .map(|(_, id)| Value::String(id))
        .collect();
    Ok(json!({ "ids": selected }))
}

fn steer_restored_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let ids = string_list(input, "ids");
    let queued = value_list(input, "queued");
    let restored: Vec<Value> = ids
        .into_iter()
        .enumerate()
        .filter(|(index, _)| queued.get(*index).and_then(Value::as_bool) == Some(true))
        .map(|(_, id)| Value::String(id))
        .collect();
    Ok(json!({ "restored": restored }))
}

fn merge_trace_usage(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let trace = input.get("trace").cloned().unwrap_or(Value::Null);
    let usage = input.get("usage").filter(|value| value.is_object());
    let Some(mut merged) = trace.as_object().cloned() else {
        return Ok(Value::Null);
    };
    if let Some(usage) = usage.and_then(Value::as_object) {
        for key in ["tokens", "cachedInput", "costUsd"] {
            if let Some(value) = usage.get(key) {
                merged.insert(key.to_string(), value.clone());
            }
        }
    }
    Ok(Value::Object(merged))
}

fn trace_tool_lines(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let steps = value_list(input, "steps");
    let mut lines: Vec<String> = Vec::new();
    for step in steps {
        if step.get("kind").and_then(Value::as_str) != Some("tool") {
            continue;
        }
        let label = step
            .get("command")
            .and_then(Value::as_str)
            .or_else(|| step.get("text").and_then(Value::as_str))
            .unwrap_or("tool");
        let state = if step.get("endedAt").is_none_or(Value::is_null) {
            "interrupted"
        } else if step.get("failed").and_then(Value::as_bool) == Some(true) {
            "failed"
        } else {
            "completed"
        };
        lines.push(format!("{label} ({state})"));
    }
    Ok(Value::String(lines.join("\n")))
}

fn usage_add(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let key = text_or(input, "key", "").to_string();
    let tokens = number(input, "tokens").unwrap_or(0.0);
    let cached_input = number(input, "cachedInput").unwrap_or(0.0);
    let cost = number(input, "costUsd");
    let counts = input.get("counts").and_then(Value::as_bool) == Some(true);
    with_state(request, |state| {
        let entry = state
            .usage_totals
            .entry(key)
            .or_insert_with(|| {
                json!({
                    "turns": 0,
                    "tokens": 0.0,
                    "cachedInput": 0.0,
                    "costUsd": 0.0
                })
            });
        let turns = entry.get("turns").and_then(Value::as_i64).unwrap_or(0) + 1;
        let total_tokens = entry.get("tokens").and_then(Value::as_f64).unwrap_or(0.0) + tokens;
        let total_cached = entry.get("cachedInput").and_then(Value::as_f64).unwrap_or(0.0) + cached_input;
        let total_cost = entry.get("costUsd").and_then(Value::as_f64).unwrap_or(0.0)
            + cost.unwrap_or(0.0);
        *entry = json!({
            "turns": turns,
            "tokens": total_tokens,
            "cachedInput": total_cached,
            "costUsd": total_cost
        });
        if counts {
            Ok(json!({
                "turns": turns,
                "tokens": total_tokens,
                "cachedInput": total_cached,
                "costUsd": if cost.is_some() { Value::from(total_cost) } else { Value::Null }
            }))
        } else {
            Ok(Value::Null)
        }
    })
}

fn usage_get(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let key = text_or(input, "key", "").to_string();
    with_state(request, |state| {
        Ok(state
            .usage_totals
            .get(&key)
            .cloned()
            .unwrap_or(Value::Null))
    })
}

fn usage_clear(request: &Value) -> Result<Value, String> {
    with_state(request, |state| {
        state.usage_totals.clear();
        Ok(Value::Null)
    })
}

fn provider_failure_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let cause = text_or(input, "causeCode", "");
    let provider = text_or(input, "provider", "");
    let quiet = flag(input, "quiet");
    let reset_delay_ms = number(input, "resetDelayMs");
    let is_balance = flag(input, "isBalance");
    let is_gemini_license = flag(input, "isGeminiLicense");
    let token_refused = flag(input, "tokenRefused");
    let refused = cause == "authentication";
    let not_offered = cause == "model_not_found" && provider == "claude";
    let spent = quiet && reset_delay_ms.is_none() && is_balance;
    let usage_limit = cause == "usage_limit";
    let continued_after_work = flag(input, "stoppedAfterWork")
        && (CONTINUE_CAUSES.contains(&cause) || usage_limit);
    Ok(json!({
        "resetDelayMs": number_or_null(reset_delay_ms),
        "spent": spent,
        "refused": refused,
        "notOffered": not_offered,
        "unlicensed": is_gemini_license,
        "usageLimit": usage_limit,
        "tokenRefused": token_refused,
        "failedAfterWork": flag(input, "stoppedAfterWork") && CONTINUE_CAUSES.contains(&cause),
        "spentAfterWork": flag(input, "stoppedAfterWork") && usage_limit,
        "mayContinue": continued_after_work,
        "failoverCause": FAILOVER_CAUSES.contains(&cause),
        "poolPassOver": POOL_PASS_OVER_CAUSES.contains(&cause),
        "temporary": TEMPORARY_REQUEST_CAUSES.contains(&cause)
    }))
}

fn image_limit_chat(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let agent_id = text_or(input, "agentId", "").to_string();
    let turn_id = text_or(input, "turnId", "").to_string();
    let model = text(input, "model").map(str::to_string);
    let public_thread = text_or(input, "publicThreadId", "").to_string();
    let eligible = !flag(input, "executionThread") && !flag(input, "routineSession");
    if !eligible || public_thread.is_empty() {
        return Ok(Value::Null);
    }
    let key = format!("{agent_id}\u{0}{public_thread}");
    Ok(json!({
        "key": key,
        "model": model.map(Value::String).unwrap_or(Value::Null),
        "turnId": turn_id
    }))
}

fn image_limit_get(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let key = text_or(input, "key", "").to_string();
    with_state(request, |state| {
        Ok(match state.image_limit_chats.get(&key) {
            Some(model) => json!({
                "present": true,
                "model": model.clone().map(Value::String).unwrap_or(Value::Null)
            }),
            None => json!({ "present": false, "model": Value::Null }),
        })
    })
}

fn image_limit_note(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let key = text_or(input, "key", "").to_string();
    let model = text(input, "model").map(str::to_string);
    let status = text_or(input, "status", "");
    let image_count = flag(input, "imageCount");
    with_state(request, |state| {
        if status == "completed" {
            state.image_limit_chats.shift_remove(&key);
        }
        if status != "failed" || !image_count {
            return Ok(Value::Null);
        }
        state.image_limit_chats.shift_remove(&key);
        state.image_limit_chats.insert(key.clone(), model.clone());
        while state.image_limit_chats.len() as i64 > IMAGE_LIMIT_CHAT_LIMIT {
            let oldest = state.image_limit_chats.keys().next().cloned();
            if let Some(oldest) = oldest {
                state.image_limit_chats.shift_remove(&oldest);
            } else {
                break;
            }
        }
        Ok(Value::Null)
    })
}

fn image_limit_forget(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let key = text_or(input, "key", "").to_string();
    with_state(request, |state| {
        state.image_limit_chats.shift_remove(&key);
        Ok(Value::Null)
    })
}

fn image_limit_keys(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let agent_id = text_or(input, "agentId", "").to_string();
    let prefix = format!("{agent_id}\u{0}");
    with_state(request, |state| {
        let keys: Vec<Value> = state
            .image_limit_chats
            .keys()
            .filter(|key| key.starts_with(&prefix))
            .cloned()
            .map(Value::String)
            .collect();
        Ok(Value::Array(keys))
    })
}

fn plan_state_record(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let key = text_or(input, "key", "").to_string();
    let id = text_or(input, "id", "").to_string();
    let text_value = text(input, "text").map(str::to_string);
    let status = text(input, "status").map(str::to_string);
    let total = integer(input, "total");
    let current = integer(input, "current");
    with_state(request, |state| {
        let entry = state.plan_states.entry(key).or_insert_with(|| json!({}));
        if let Some(record) = entry.as_object_mut() {
            record.insert("id".to_string(), Value::String(id));
            if let Some(text_value) = text_value {
                record.insert("text".to_string(), Value::String(text_value));
            }
            if let Some(status) = status {
                record.insert("status".to_string(), Value::String(status));
            }
            record.insert(
                "total".to_string(),
                total.map(Value::from).unwrap_or(Value::Null),
            );
            record.insert(
                "current".to_string(),
                current.map(Value::from).unwrap_or(Value::Null),
            );
        }
        Ok(entry.clone())
    })
}

fn compaction_state_record(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let thread_id = text_or(input, "threadId", "").to_string();
    let status = text_or(input, "status", "running").to_string();
    let kind = text(input, "kind").map(str::to_string);
    let turn_id = text(input, "turnId").map(str::to_string);
    with_state(request, |state| {
        state.compaction_states.insert(
            thread_id.clone(),
            json!({
                "threadId": thread_id,
                "status": status,
                "kind": kind,
                "turnId": turn_id
            }),
        );
        Ok(Value::Null)
    })
}

fn compaction_state_get(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let thread_id = text_or(input, "threadId", "").to_string();
    with_state(request, |state| {
        Ok(state
            .compaction_states
            .get(&thread_id)
            .cloned()
            .unwrap_or(Value::Null))
    })
}

fn completion_state_record(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let turn_id = text_or(input, "turnId", "").to_string();
    let status = text_or(input, "status", "").to_string();
    let quiet = flag(input, "quiet");
    let continuation = flag(input, "continuation");
    let attention_cleared = flag(input, "attentionCleared");
    with_state(request, |state| {
        state.completion_states.insert(
            turn_id.clone(),
            json!({
                "turnId": turn_id,
                "status": status,
                "quiet": quiet,
                "continuation": continuation,
                "attentionCleared": attention_cleared
            }),
        );
        Ok(Value::Null)
    })
}

fn completion_state_get(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let turn_id = text_or(input, "turnId", "").to_string();
    with_state(request, |state| {
        Ok(state
            .completion_states
            .get(&turn_id)
            .cloned()
            .unwrap_or(Value::Null))
    })
}

fn attention_state_record(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let thread_id = text_or(input, "threadId", "").to_string();
    let turn_id = text_or(input, "turnId", "").to_string();
    let cleared = flag(input, "cleared");
    let completed = flag(input, "completed");
    with_state(request, |state| {
        state.attention_states.insert(
            format!("{thread_id}\u{0}{turn_id}"),
            json!({
                "threadId": thread_id,
                "turnId": turn_id,
                "cleared": cleared,
                "completed": completed
            }),
        );
        Ok(Value::Null)
    })
}

fn attention_state_clear(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let thread_id = text_or(input, "threadId", "").to_string();
    let turn_id = text_or(input, "turnId", "").to_string();
    with_state(request, |state| {
        let cleared = state
            .attention_states
            .shift_remove(&format!("{thread_id}\u{0}{turn_id}"))
            .is_some();
        Ok(Value::Bool(cleared))
    })
}

fn completion_move_base(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let may_run_again = flag(input, "mayRunAgain");
    let may_continue = flag(input, "mayContinue");
    let failed_after_work = flag(input, "failedAfterWork");
    let spent_after_work = flag(input, "spentAfterWork");
    let may_fail_over = flag(input, "mayFailOver");
    let may_continue_on_backup = flag(input, "mayContinueOnBackup");
    let failed_key_present = flag(input, "failedKeyPresent");
    let count = integer(input, "count").unwrap_or(0);
    let channel_task = flag(input, "channelTask");
    let failover_clear = flag(input, "failoverClear");
    let failed_on_provider = flag(input, "failedOnProvider");
    let token_refused = flag(input, "tokenRefused");
    let channel_null = flag(input, "channelNull");
    let cause = text_or(input, "causeCode", "");
    let all_teammate_reply = flag(input, "allTeammateReply");
    let backup_takes =
        ((may_run_again || failed_after_work) && may_fail_over) || (spent_after_work && may_continue_on_backup);
    let moves_to_backup = (may_run_again || may_continue)
        && failed_key_present
        && count > 0
        && !channel_task
        && failover_clear
        && backup_takes;
    let may_run_here = !moves_to_backup
        && (may_run_again || (failed_on_provider && token_refused))
        && failed_key_present
        && count > 0
        && failover_clear;
    let channel_runs_again_pre = may_run_here
        && channel_task
        && count == 1
        && cause == "empty_answer";
    let runs_again_base = may_run_here
        && channel_null
        && (token_refused || (cause == "empty_answer" && all_teammate_reply));
    Ok(json!({
        "backupTakes": backup_takes,
        "movesToBackup": moves_to_backup,
        "mayRunHere": may_run_here,
        "channelRunsAgainPre": channel_runs_again_pre,
        "runsAgainBase": runs_again_base
    }))
}

fn completion_delivery_split(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let moves_to_backup = flag(input, "move");
    let answered = value_list(input, "answered");
    let count = integer(input, "count").unwrap_or(0).max(0) as usize;
    let mut answered_indices: Vec<Value> = Vec::new();
    let mut open_indices: Vec<Value> = Vec::new();
    for index in 0..count {
        let is_answered = moves_to_backup
            && answered.get(index).and_then(Value::as_bool) == Some(true);
        if is_answered {
            answered_indices.push(Value::from(index as i64));
        } else {
            open_indices.push(Value::from(index as i64));
        }
    }
    let failed_over = moves_to_backup && !open_indices.is_empty();
    let answered_only = moves_to_backup && open_indices.is_empty();
    Ok(json!({
        "answered": answered_indices,
        "open": open_indices,
        "failedOver": failed_over,
        "answeredOnly": answered_only
    }))
}

fn new_failed_subagents(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let previous = value_list(input, "previous");
    let next = value_list(input, "next");
    let mut failed_before: Vec<String> = Vec::new();
    for subagent in previous {
        if subagent.get("status").and_then(Value::as_str) == Some("failed") {
            if let Some(id) = subagent.get("id").and_then(Value::as_str) {
                failed_before.push(id.to_string());
            }
        }
    }
    let mut rows: Vec<Value> = Vec::new();
    for subagent in next {
        if subagent.get("status").and_then(Value::as_str) != Some("failed") {
            continue;
        }
        let Some(id) = subagent.get("id").and_then(Value::as_str) else {
            continue;
        };
        if failed_before.iter().any(|known| known == id) {
            continue;
        }
        rows.push(json!({
            "id": id,
            "title": subagent.get("title").cloned().unwrap_or(Value::Null)
        }));
    }
    Ok(Value::Array(rows))
}

fn carries_handoff(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let texts = string_list(input, "texts");
    Ok(Value::Bool(
        texts.iter().any(|text| text.starts_with("Continue this OpenBot conversation.")),
    ))
}

fn empty_answer_classification(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let item_type = text_or(input, "type", "");
    let phase = text(input, "phase");
    let text_value = text(input, "text");
    let empty = item_type == "agentMessage"
        && phase != Some("commentary")
        && !has_text(text_value);
    Ok(Value::Bool(empty))
}

fn compaction_failure_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let held_loop = flag(input, "heldLoop");
    let held_stalled = flag(input, "heldStalled");
    let stalled = flag(input, "stalled");
    let loop_message = flag(input, "loopMessage");
    let model_variable = text(input, "modelVariable");
    let provider = text_or(input, "provider", "");
    let stopped = stalled || loop_message || held_stalled;
    let key = if loop_message {
        "loop"
    } else if model_variable.is_some() {
        "connectionLostAddress"
    } else {
        "connectionLost"
    };
    Ok(json!({
        "ignore": held_loop,
        "stopped": stopped,
        "loop": loop_message,
        "key": key,
        "provider": provider
    }))
}

fn completion_message_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let outcome = text_or(input, "outcome", "");
    let quiet = flag(input, "quiet");
    let quiet_turn = flag(input, "quietTurn");
    let follow_up = flag(input, "followUp");
    let continuation = flag(input, "continuation");
    let plan_stopped = flag(input, "planStopped");
    let limit_reached = flag(input, "limitReached");
    let requeued = flag(input, "requeued");
    let own_lane = flag(input, "ownLane");
    let routine_session = flag(input, "routineSession");
    let messaging_lane = flag(input, "messagingLane");
    let deliveries_count = integer(input, "deliveriesCount").unwrap_or(0);
    let has_turn_messages = flag(input, "hasTurnMessages");
    let sign_in_expired = flag(input, "signInExpired");
    let provider_present = flag(input, "providerPresent");
    let has_answer_text = flag(input, "hasAnswerText");
    let all_user_deliveries = flag(input, "allUserDeliveries");
    let limited = flag(input, "limited");
    let failed_continuation = !continuation && outcome == "failed";
    let sign_in_failure = own_lane && outcome == "failed" && !messaging_lane && sign_in_expired;
    let turn_failure = own_lane
        && outcome == "failed"
        && !messaging_lane
        && !routine_session
        && !continuation
        && !limited
        && !has_answer_text
        && deliveries_count > 0
        && all_user_deliveries
        && !sign_in_expired
        && provider_present;
    let stopped_notice = outcome == "interrupted"
        && !requeued
        && own_lane
        && !routine_session
        && !messaging_lane
        && (deliveries_count > 0 || has_turn_messages);
    let continuation_text = if !continuation {
        if plan_stopped {
            Some("status.agent.planStopped")
        } else if limit_reached {
            Some("status.agent.continuationLimitReached")
        } else {
            None
        }
    } else {
        None
    };
    Ok(json!({
        "quiet": quiet,
        "quietTurn": quiet_turn,
        "followUp": follow_up,
        "failedContinuation": failed_continuation,
        "signInFailure": sign_in_failure,
        "turnFailure": turn_failure,
        "stoppedNotice": stopped_notice,
        "systemKey": continuation_text
    }))
}

fn apply_item_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let running_present = flag(input, "running");
    let is_tool = flag(input, "isTool");
    let has_completed = flag(input, "completed");
    let item_id = text(input, "id");
    let open_before = string_list(input, "openTools");
    let mut last_tool_closed = false;
    let mut open_after = open_before.clone();
    if running_present && is_tool && item_id.is_some() && !item_id.as_deref().unwrap_or("").is_empty() {
        let id = item_id.unwrap_or("");
        if has_completed {
            let had = open_after.iter().any(|open| open == id);
            open_after.retain(|open| open != id);
            last_tool_closed = had && open_after.is_empty();
        } else if !open_after.iter().any(|open| open == id) {
            open_after.push(id.to_string());
        }
    }
    Ok(json!({
        "openTools": open_after,
        "lastToolClosed": last_tool_closed,
        "trackTool": running_present && is_tool && item_id.is_some()
    }))
}

fn trace_step_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let has_id = flag(input, "hasId");
    let is_tool = flag(input, "isTool");
    let item_type = text_or(input, "type", "");
    let phase = text(input, "phase");
    let no_update = flag(input, "noUpdate");
    let completed = flag(input, "completed");
    let failed = flag(input, "failed");
    let kind = if !has_id {
        None
    } else if is_tool {
        Some("tool")
    } else if item_type == "agentMessage" {
        Some(if phase == Some("commentary") {
            "reasoning"
        } else {
            "message"
        })
    } else {
        None
    };
    Ok(json!({
        "recordNoUpdate": has_id && is_tool && no_update,
        "observe": kind.is_some(),
        "kind": kind,
        "toolFailed": is_tool && completed && failed
    }))
}

fn attention_turn_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let status = text_or(input, "status", "");
    let reported = text_or(input, "reported", "");
    let no_answer = flag(input, "noAnswer");
    let completed = status == "completed";
    let failed = status == "failed" || (reported == "failed" && no_answer);
    let emit_failure = failed && !flag(input, "turnError");
    Ok(json!({
        "completed": completed,
        "clearCompleted": completed,
        "failureSignal": emit_failure
    }))
}

fn notification_item_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let item_type = text_or(input, "type", "");
    let phase = text(input, "phase");
    let method = text_or(input, "method", "");
    let provider = text_or(input, "provider", "");
    let has_text = flag(input, "hasText");
    let empty_answer = item_type == "agentMessage"
        && phase != Some("commentary")
        && !has_text;
    let is_message = item_type == "agentMessage";
    let is_context_compaction = item_type == "contextCompaction";
    let is_collab = item_type == "collabAgentToolCall";
    let is_agent_activity = item_type == "subAgentActivity";
    let is_user_message = item_type == "userMessage";
    Ok(json!({
        "emptyAnswer": empty_answer,
        "isAgentMessage": is_message,
        "isContextCompaction": is_context_compaction,
        "isCollabAgentToolCall": is_collab,
        "isSubAgentActivity": is_agent_activity,
        "isUserMessage": is_user_message,
        "codexAutoReview": method == "item/completed" && provider == "codex"
    }))
}

fn completion_final_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let outcome = text_or(input, "outcome", "");
    let reported_failure = flag(input, "reportedFailure");
    let running_present = flag(input, "runningPresent");
    let running_acted = flag(input, "runningActed");
    let running_unprompted = flag(input, "runningUnprompted");
    let no_update_called = flag(input, "noUpdateCalled");
    let writes_no_answer = flag(input, "writesNoAnswer");
    let results_after_answer = flag(input, "resultsAfterAnswer");
    let continues_quiet = flag(input, "continuesQuiet");
    let quiet_routine = flag(input, "quietRoutine");
    let own_task_reports = flag(input, "ownTaskReports");
    let settled_routine = flag(input, "settledRoutine");
    let settled_channel = flag(input, "settledChannel");
    let dropped_no_update = flag(input, "droppedNoUpdate");
    let routine_session = flag(input, "routineSession");
    let channel_turn = flag(input, "channelTurn");
    let task_turn = flag(input, "taskTurn");
    let lane_task_present = flag(input, "laneTaskPresent");
    let deliveries_count = integer(input, "deliveriesCount").unwrap_or(0);
    let continues_count = integer(input, "continuesCount").unwrap_or(0);
    let routine_delivery = flag(input, "routineDelivery");
    let latest_assistant = flag(input, "latestAssistant");
    let routine_delivery_query = flag(input, "routineDeliveryQuery");
    let settles = outcome == "completed" && !reported_failure;
    let late_result = settles
        && no_update_called
        && writes_no_answer
        && results_after_answer;
    let quiet_turn = settles && (continues_quiet || quiet_routine || late_result);
    let silent_task_report =
        settles && running_present && !running_acted && writes_no_answer && own_task_reports;
    let quiet = silent_task_report
        || (settles
            && (if quiet_turn {
                settled_routine
            } else if settled_channel {
                true
            } else {
                !channel_turn && dropped_no_update
            }));
    let follow_up = settles
        && running_present
        && running_unprompted
        && deliveries_count == 0
        && continues_count > 0;
    let marker_answer = latest_assistant && routine_delivery && flag(input, "latestNoUpdateAnswer");
    let routine_answered = routine_session
        && routine_delivery_query
        && outcome == "completed"
        && !quiet
        && !marker_answer
        && latest_assistant;
    let plan_mode_allowed = outcome == "completed"
        && !reported_failure
        && running_present
        && !silent_task_report
        && !channel_turn
        && !routine_session
        && (!task_turn || lane_task_present);
    Ok(json!({
        "settles": settles,
        "lateResult": late_result,
        "quietTurn": quiet_turn,
        "str": silent_task_report,
        "quiet": quiet,
        "followUp": follow_up,
        "markerAnswer": marker_answer,
        "routineAnswered": routine_answered,
        "planModeAllowed": plan_mode_allowed
    }))
}

fn fold_history_steps(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let steps = value_list(input, "steps");
    let mut tool_count = 0_i64;
    let mut failed_count = 0_i64;
    let mut last_lines: Vec<Value> = Vec::new();
    for step in steps {
        if step.get("kind").and_then(Value::as_str) != Some("tool") {
            continue;
        }
        tool_count += 1;
        let failed = step.get("failed").and_then(Value::as_bool) == Some(true);
        if failed {
            failed_count += 1;
        }
        let label = step
            .get("command")
            .and_then(Value::as_str)
            .or_else(|| step.get("text").and_then(Value::as_str))
            .unwrap_or("");
        last_lines.push(json!({
            "line": label,
            "endedAtNull": step.get("endedAt").is_none_or(Value::is_null),
            "failed": failed
        }));
    }
    let keep = last_lines.len().saturating_sub(NO_RESULT_STEP_LIMIT);
    let shown: Vec<Value> = last_lines.into_iter().skip(keep).collect();
    Ok(json!({
        "toolCount": tool_count,
        "failedCount": failed_count,
        "shownSteps": shown
    }))
}

fn started_task_reports(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let entries = value_list(input, "entries");
    let mut order: Vec<String> = Vec::new();
    let mut grouped: IndexMap<String, Vec<String>> = IndexMap::new();
    for entry in entries {
        let Some(origin) = entry.get("origin").and_then(Value::as_str) else {
            continue;
        };
        let Some(text_value) = entry.get("text").and_then(Value::as_str) else {
            continue;
        };
        if !grouped.contains_key(origin) {
            order.push(origin.to_string());
        }
        grouped
            .entry(origin.to_string())
            .or_default()
            .push(text_value.to_string());
    }
    let mut out: Vec<Value> = Vec::new();
    for origin in order {
        let lines = grouped.shift_remove(&origin).unwrap_or_default();
        out.push(json!([
            origin,
            lines.into_iter().map(Value::String).collect::<Vec<_>>()
        ]));
    }
    Ok(Value::Array(out))
}

fn streaming_delta_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let method = text_or(input, "method", "");
    let delta_non_blank = flag(input, "deltaNonBlank");
    let commentary = flag(input, "itemTypeCommentary");
    let message_text_empty = flag(input, "messageTextEmpty");
    let mark_agent = method == "item/agentMessage/delta" && delta_non_blank && !commentary;
    let reasoning_method = method.starts_with("item/reasoning/");
    let trace_kind = if reasoning_method || commentary {
        "reasoning"
    } else {
        "message"
    };
    let skip_empty_summary =
        method == "item/reasoning/summaryPartAdded" && message_text_empty;
    Ok(json!({
        "markAgent": mark_agent,
        "markAny": delta_non_blank,
        "traceKind": trace_kind,
        "skipEmptySummaryPart": skip_empty_summary
    }))
}

fn context_usage_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let total_tokens = number(input, "totalTokens");
    let window = number(input, "contextWindow");
    let auto_at = number(input, "autoCompactAt");
    let used_percent = match (total_tokens, window) {
        (Some(total), Some(limit)) if limit > 0.0 => {
            Some(((total / limit) * 100.0).clamp(0.0, 100.0))
        }
        _ => None,
    };
    let should_compact = match (used_percent, auto_at) {
        (Some(percent), Some(threshold)) => percent >= threshold,
        _ => false,
    };
    Ok(json!({
        "usedPercent": number_or_null(used_percent),
        "shouldCompact": should_compact
    }))
}

fn cancel_interrupt_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let keep_recoverable = flag(input, "keepRecoverable");
    let routine_session = flag(input, "routineSession");
    let has_starting_deliveries = flag(input, "hasStartingDeliveries");
    let quiet_stop = flag(input, "quietStop");
    let terminal = if quiet_stop { "completed" } else { "interrupted" };
    let recoverable = keep_recoverable && !routine_session && has_starting_deliveries;
    Ok(json!({
        "recoverable": recoverable,
        "terminal": terminal,
        "clearCompactionDeadline": flag(input, "observedCompaction"),
        "abandonCompaction": true
    }))
}

fn refusal_classify_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let provider = text_or(input, "provider", "");
    let message = text_or(input, "message", "");
    let image_limit_repeated = flag(input, "imageLimitRepeated");
    let context_window = number(input, "contextWindow");
    let local_server = flag(input, "localServer");
    let refused_gemini = provider == "antigravity"
        && contains_phrase_ci(message, "request had invalid authentication credentials");
    let image_count = provider == "antigravity"
        && (contains_phrase_ci(message, "image count")
            || contains_phrase_ci(message, "too many images"));
    let context_full = contains_phrase_ci(message, "context window")
        || contains_phrase_ci(message, "too many tokens")
        || contains_phrase_ci(message, "maximum context length");
    let refused = provider == "codex"
        && (contains_phrase_ci(message, "refused")
            || contains_phrase_ci(message, "policy violation")
            || contains_phrase_ci(message, "cyberpolicy")
            || contains_phrase_ci(message, "misalignmentpolicyviolation"));
    let image_repeated = image_limit_repeated && image_count;
    Ok(json!({
        "refusedGemini": refused_gemini,
        "imageCount": image_count,
        "imageLimitRepeated": image_repeated,
        "contextFull": context_full,
        "refused": refused || refused_gemini || image_repeated,
        "modelWindow": {
            "contextWindow": number_or_null(context_window),
            "localServer": local_server
        }
    }))
}

fn quiet_hold_state_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let turn_id = text_or(input, "turnId", "").to_string();
    let message_id = text_or(input, "messageId", "").to_string();
    let held = flag(input, "held");
    let fresh = flag(input, "fresh");
    let running = flag(input, "running");
    let may_become = flag(input, "mayBecome");
    let quiet_routine = flag(input, "quietRoutine");
    let hold = (held || fresh) && running && may_become && quiet_routine;
    with_state(request, |state| {
        let entry = state
            .held_quiet_answers
            .entry(turn_id.clone())
            .or_default();
        if hold && !held {
            entry.insert(
                message_id.clone(),
                json!({
                    "messageId": message_id,
                    "fresh": fresh
                }),
            );
        } else if !hold && held {
            entry.shift_remove(&message_id);
        }
        let should_release = entry.is_empty();
        if should_release {
            state.held_quiet_answers.shift_remove(&turn_id);
        }
        Ok(json!({
            "hold": hold,
            "held": !hold && held,
            "empty": should_release
        }))
    })
}

fn self_started_origin_record(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let turn_id = text_or(input, "turnId", "").to_string();
    let origins = string_list(input, "origins");
    with_state(request, |state| {
        state.self_started_origins.shift_remove(&turn_id);
        if origins.is_empty() {
            return Ok(Value::Null);
        }
        state.self_started_origins.insert(turn_id, origins);
        while state.self_started_origins.len() > SELF_STARTED_ORIGIN_LIMIT {
            let oldest = state.self_started_origins.keys().next().cloned();
            if let Some(oldest) = oldest {
                state.self_started_origins.shift_remove(&oldest);
            } else {
                break;
            }
        }
        Ok(Value::Null)
    })
}

fn self_started_origin_get(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let turn_id = text_or(input, "turnId", "").to_string();
    with_state(request, |state| {
        Ok(state
            .self_started_origins
            .get(&turn_id)
            .map(|origins| {
                Value::Array(origins.iter().cloned().map(Value::String).collect())
            })
            .unwrap_or(Value::Null))
    })
}

fn request_search_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let turn_id = text_or(input, "turnId", "").to_string();
    let completed = value_list(input, "completed");
    let origins = value_list(input, "origins");
    with_state(request, |state| {
        let mut pending: Vec<String> = vec![turn_id];
        let mut turns: IndexSet<String> = IndexSet::new();
        let mut requests: Vec<Value> = Vec::new();
        let mut next: Vec<String> = Vec::new();
        let mut completed_index = 0_usize;
        let mut origins_index = 0_usize;
        while !pending.is_empty() && turns.len() < REQUEST_SEARCH_TURN_LIMIT {
            next.clear();
            for candidate in pending.iter() {
                if turns.contains(candidate) {
                    continue;
                }
                turns.insert(candidate.clone());
                let row = completed.get(completed_index).and_then(Value::as_array);
                completed_index += 1;
                if let Some(row) = row
                    && !row.is_empty()
                {
                    requests.extend(row.iter().cloned());
                } else {
                    let recorded = origins
                        .get(origins_index)
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    origins_index += 1;
                    for origin in recorded {
                        if let Some(origin) = origin.as_str() {
                            next.push(origin.to_string());
                        }
                    }
                    if let Some(stored) = state.self_started_origins.get(candidate) {
                        for origin in stored {
                            next.push(origin.clone());
                        }
                    }
                }
            }
            pending = next.clone();
        }
        Ok(json!({
            "requests": requests,
            "turns": turns.into_iter().map(Value::String).collect::<Vec<_>>()
        }))
    })
}

fn last_event_at_record(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let agent_id = text_or(input, "agentId", "").to_string();
    let now = number(input, "now").unwrap_or(0.0);
    with_state(request, |state| {
        state.last_event_at.insert(agent_id, now);
        Ok(Value::Null)
    })
}

fn last_event_at_get(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let agent_id = text_or(input, "agentId", "").to_string();
    with_state(request, |state| {
        Ok(number_or_null(state.last_event_at.get(&agent_id).copied()))
    })
}

fn last_event_at_forget(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let agent_id = text_or(input, "agentId", "").to_string();
    with_state(request, |state| {
        state.last_event_at.shift_remove(&agent_id);
        Ok(Value::Null)
    })
}

fn apply_subagents_decision(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let message_found = flag(input, "messageFound");
    let running_turn = flag(input, "runningHasTurn");
    let stored_present = flag(input, "storedPresent");
    if !message_found && !running_turn && !stored_present {
        return Ok(json!({
            "action": "trackOnly",
            "unreadKeys": [],
            "statesEqual": false
        }));
    }
    let mut unread: Vec<Value> = Vec::new();
    if flag(input, "noRunningForAgentThread") {
        for item in value_list(input, "unreadCandidates") {
            let background = flag(item, "background");
            let status = item.get("status").and_then(Value::as_str);
            let previous_running = flag(item, "previousRunning");
            if background && status != Some("running") && previous_running {
                unread.push(Value::String(
                    item.get("subagentId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ));
            }
        }
    }
    Ok(json!({
        "action": "proceed",
        "unreadKeys": unread,
        "statesEqual": flag(input, "statesEqual")
    }))
}

fn drop_skipped_welcome_reply(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let has_skipped = flag(input, "hasSkipped");
    let turn_id = text_or(input, "turnId", "");
    let mut removed: Vec<Value> = Vec::new();
    if has_skipped {
        let prefix = format!("{turn_id}:");
        for message in value_list(input, "messages").iter().rev() {
            let message_id = message.get("id").and_then(Value::as_str).unwrap_or("");
            let author = message.get("author").and_then(Value::as_str).unwrap_or("");
            let own_notice = author == "system" && message_id.starts_with(&prefix);
            let own_reply = author == "assistant"
                && (message.get("turnId").and_then(Value::as_str) == Some(turn_id)
                    || message.get("itemTurnId").and_then(Value::as_str) == Some(turn_id)
                    || message_id.starts_with(&prefix));
            if own_notice || own_reply {
                removed.push(Value::String(message_id.to_string()));
            }
        }
    }
    Ok(json!({ "removedIds": removed }))
}

fn finish_result_decision(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    if !flag(input, "resultPresent") || !flag(input, "mayContinue") {
        return Ok(json!({
            "action": "null",
            "logRoutineOnly": false,
            "gap": Value::Null
        }));
    }
    let gap = text(input, "gapText");
    let suppress = gap.is_some()
        && flag(input, "userTurn")
        && flag(input, "gapIsRoutineOnlyTool");
    Ok(json!({
        "action": if suppress { "null" } else { "gap" },
        "logRoutineOnly": suppress,
        "gap": string_or_null(gap)
    }))
}

fn turn_timing_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let start = input.get("start").filter(|value| value.is_object());
    let started_at = number(input, "startedAt").unwrap_or(0.0);
    let sent_at = number(input, "sentAt");
    let first_output_at = number(input, "firstOutputAt");
    let picked_at = start.and_then(|value| value.get("pickedAt")).and_then(Value::as_f64);
    let provider_start_ms = start
        .and_then(|value| value.get("providerStartMs"))
        .and_then(Value::as_f64);
    let queue_wait = match (picked_at, sent_at) {
        (Some(picked), Some(sent)) => Some((picked - sent).max(0.0)),
        _ => None,
    };
    let start_ms = picked_at.map(|picked| (started_at - picked).max(0.0));
    let first_output = first_output_at.map(|first| first - started_at);
    Ok(json!({
        "queueWaitMs": number_or_null(queue_wait),
        "startMs": number_or_null(start_ms),
        "providerStartMs": number_or_null(provider_start_ms),
        "firstOutputMs": number_or_null(first_output),
        "compacted": flag(input, "compacted"),
        "contextTokens": number(input, "contextTokens").map(Value::from).unwrap_or(Value::Null),
        "contextWindowTokens": number(input, "contextWindowTokens").map(Value::from).unwrap_or(Value::Null)
    }))
}

fn quiet_end_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let stop_kills = flag(input, "stopKills");
    let silent_for = number(input, "silentForMs").unwrap_or(0.0);
    let quiet_for = number(input, "quietForMs").unwrap_or(0.0);
    let since_call = number(input, "sinceCallMs").unwrap_or(0.0);
    let quiet_max = number(input, "quietEndMaxMs").unwrap_or(0.0);
    let open_tools = integer(input, "openToolsCount").unwrap_or(0);
    let attention = flag(input, "hasAttention");
    let repeated = flag(input, "repeated");
    if stop_kills {
        return Ok(json!({ "action": "resetSilent" }));
    }
    if open_tools > 0 || attention {
        return Ok(json!({ "action": "waitBusy" }));
    }
    if silent_for < quiet_for && since_call < quiet_max {
        return Ok(json!({
            "action": "waitSilent",
            "waitMs": (quiet_for - silent_for).min(quiet_max - since_call)
        }));
    }
    let log_kind = if repeated {
        "repeated"
    } else if silent_for < quiet_for {
        "timeout"
    } else {
        "silent"
    };
    Ok(json!({ "action": "stop", "logKind": log_kind }))
}

fn compaction_handoff_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let thread_id = text(input, "threadId");
    let client_id = text(input, "clientId");
    let compaction_turn = flag(input, "isCompactionTurn");
    let progress_threshold = integer(input, "progressThreshold").unwrap_or(HANDOFF_PROGRESS_TOOL_CALLS);
    let compaction_limit = integer(input, "compactionLimit").unwrap_or(HANDOFF_COMPACTION_LIMIT);
    let turns = value_list(input, "turns");
    let mut actions: Vec<Value> = Vec::new();
    for entry in turns {
        let turn_id = entry.get("turnId").cloned().unwrap_or(Value::Null);
        let thread_matches = match (thread_id, entry.get("threadId").and_then(Value::as_str)) {
            (Some(left), Some(right)) => left == right,
            _ => flag(entry, "threadMatches"),
        };
        let client_matches = match (client_id, entry.get("clientId").and_then(Value::as_str)) {
            (Some(left), Some(right)) => left == right,
            _ => flag(entry, "clientMatches"),
        };
        let is_compaction = entry
            .get("isCompactionTurn")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| {
                compaction_turn
                    && entry.get("threadId").and_then(Value::as_str) == thread_id
                    && entry.get("clientId").and_then(Value::as_str) == client_id
            });
        if !thread_matches || !client_matches || is_compaction {
            actions.push(Value::Null);
            continue;
        }
        let tools_size = integer(entry, "toolsSinceSize").unwrap_or(0);
        let current_count = integer(entry, "handoffCompactions").unwrap_or(0);
        let new_count = if tools_size >= progress_threshold {
            1
        } else {
            current_count + 1
        };
        let stop_loop = new_count >= compaction_limit;
        actions.push(json!({
            "turnId": turn_id,
            "newCount": new_count,
            "stopLoop": stop_loop
        }));
    }
    Ok(json!({ "actions": actions }))
}

fn usage_window_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let windows = value_list(input, "windows");
    let mut total_tokens = 0.0_f64;
    let mut total_cached = 0.0_f64;
    let mut total_cost = 0.0_f64;
    let mut max_percent = 0.0_f64;
    let mut count = 0_i64;
    for window in windows {
        let tokens = number(window, "tokens").unwrap_or(0.0);
        let cached = number(window, "cachedInput").unwrap_or(0.0);
        let cost = number(window, "costUsd").unwrap_or(0.0);
        let percent = number(window, "usedPercent").unwrap_or(0.0).clamp(0.0, 100.0);
        total_tokens += tokens;
        total_cached += cached;
        total_cost += cost;
        if percent > max_percent {
            max_percent = percent;
        }
        count += 1;
    }
    Ok(json!({
        "count": count,
        "tokens": total_tokens,
        "cachedInput": total_cached,
        "costUsd": total_cost,
        "maxPercent": max_percent
    }))
}

fn empty_result_note(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let step_count = integer(input, "stepCount").unwrap_or(0);
    let failed_count = integer(input, "failedCount").unwrap_or(0);
    let shown = value_list(input, "shownSteps");
    let files = string_list(input, "fileLines");
    let running = string_list(input, "runningTitles");
    let without_evidence = text(input, "withoutEvidence");
    let mut evidence: Vec<String> = Vec::new();
    if step_count > 0 {
        let rows: Vec<String> = shown
            .iter()
            .map(|step| {
                let line = step.get("line").and_then(Value::as_str).unwrap_or("");
                let state = if flag(step, "endedAtNull") {
                    "not finished"
                } else if flag(step, "failed") {
                    "failed"
                } else {
                    "completed"
                };
                format!("{} ({state})", if line.is_empty() { "tool" } else { line })
            })
            .collect();
        evidence.push(format!(
            "Tool steps in the turn: {step_count}, failed: {failed_count}. Last steps: {}.",
            rows.join("; ")
        ));
    }
    if !files.is_empty() {
        let start = files.len().saturating_sub(8);
        evidence.push(format!(
            "Files that the turn made ({}): {}.",
            files.len(),
            files[start..].join(", ")
        ));
    }
    if !running.is_empty() {
        let rows: Vec<String> = running
            .iter()
            .take(NO_RESULT_STEP_LIMIT)
            .map(|title| {
                if title.is_empty() {
                    "subagent".to_string()
                } else {
                    title.clone()
                }
            })
            .collect();
        evidence.push(format!(
            "Background work of the turn still runs ({}): {}.",
            running.len(),
            rows.join("; ")
        ));
    }
    if evidence.is_empty_and_fallback(without_evidence) {
        return Ok(Value::String(without_evidence.unwrap_or("").to_string()));
    }
    let unblock = if !running.is_empty() {
        "Do not send the same request again while the background work runs. Wait for it, or ask the teammate for its state."
    } else if !evidence.is_empty() {
        "Do not send the same request again. Check the steps and files above first, then finish the rest yourself or ask the teammate only for the part that is missing."
    } else {
        "Check what is done, then finish the rest yourself or send the teammate a narrower request."
    };
    Ok(Value::String(
        [
            "Status: blocked".to_string(),
            "Result: OpenBot note, not written by this teammate: the teammate's turn ended with no written result and no error. The requested work can be unfinished.".to_string(),
            format!(
                "Evidence: {}",
                if evidence.is_empty() {
                    "none".to_string()
                } else {
                    evidence.join(" ")
                }
            ),
            format!("Unblock: {unblock}"),
        ]
        .join("\n"),
    ))
}

trait EmptyEvidence {
    fn is_empty_and_fallback(&self, fallback: Option<&str>) -> bool;
}

impl EmptyEvidence for Vec<String> {
    fn is_empty_and_fallback(&self, fallback: Option<&str>) -> bool {
        self.is_empty() && fallback.is_some()
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    let name = op.strip_prefix("turnLifecycleFlow.").ok_or_else(invalid)?;
    match name {
        "create" => create_state(),
        "drop" => drop_state(&request),
        "retryReset" => retry_reset(&request),
        "retryClearDelivery" => retry_clear_delivery(&request),
        "retryRefusedAdd" => retry_refused_add(&request),
        "retryEmptyAnswerHas" => retry_empty_answer_has(&request),
        "retryFailoverAllClear" => retry_failover_all_clear(&request),
        "retryFailoverAny" => retry_failover_any(&request),
        "retryFailoverMark" => retry_failover_mark(&request),
        "retryRefusedHas" => retry_refused_has(&request),
        "retryRefusedAllClear" => retry_refused_all_clear(&request),
        "ff" => value_result(failure_flags(&request)?),
        "prn" => value_result(provider_retried_notice(&request)?),
        "mac" => value_result(model_at_capacity(&request)?),
        "cbp" => value_result(capacity_backup_plan(&request)?),
        "cc" => value_result(cause_categories(&request)?),
        "pfp" => value_result(provider_failure_plan(&request)?),
        "enp" => value_result(error_notification_plan(&request)?),
        "hae" => value_result(hold_no_answer_early(&request)?),
        "hsk" => value_result(hold_no_answer_skip(&request)?),
        "hap" => value_result(hold_no_answer_plan(&request)?),
        "nna" => value_result(note_no_answer_after_steps_plan(&request)?),
        "nsn" => value_result(note_self_started_no_answer_plan(&request)?),
        "naa" => value_result(no_answer_after_narration_action(&request)?),
        "nsa" => value_result(note_self_started_after_narration(&request)?),
        "qrt" => value_result(quiet_routine_turn_plan(&request)?),
        "rup" => value_result(request_no_update_plan(&request)?),
        "qap" => value_result(quiet_after_no_update_plan(&request)?),
        "ewr" => value_result(ends_without_reply_plan(&request)?),
        "tcs" => value_result(turn_completed_status(&request)?),
        "psd" => value_result(plan_step_decision(&request)?),
        "sfp" => value_result(steer_filter_plan(&request)?),
        "srp" => value_result(steer_restored_plan(&request)?),
        "mtu" => value_result(merge_trace_usage(&request)?),
        "ttl" => value_result(trace_tool_lines(&request)?),
        "ua" => usage_add(&request),
        "ug" => usage_get(&request),
        "uc" => usage_clear(&request),
        "imageLimitChat" => value_result(image_limit_chat(&request)?),
        "imageLimitGet" => image_limit_get(&request),
        "iln" => image_limit_note(&request),
        "ilf" => image_limit_forget(&request),
        "ilk" => image_limit_keys(&request),
        "psr" => plan_state_record(&request),
        "cst" => compaction_state_record(&request),
        "csx" => compaction_state_get(&request),
        "csr" => completion_state_record(&request),
        "csg" => completion_state_get(&request),
        "asr" => attention_state_record(&request),
        "asc" => attention_state_clear(&request),
        "cmp" => value_result(completion_move_base(&request)?),
        "cds" => value_result(completion_delivery_split(&request)?),
        "nfs" => value_result(new_failed_subagents(&request)?),
        "carriesHandoff" => value_result(carries_handoff(&request)?),
        "eac" => value_result(empty_answer_classification(&request)?),
        "cfp" => value_result(compaction_failure_plan(&request)?),
        "completionMessagePlan" => value_result(completion_message_plan(&request)?),
        "applyItemPlan" => value_result(apply_item_plan(&request)?),
        "tsp" => value_result(trace_step_plan(&request)?),
        "atp" => value_result(attention_turn_plan(&request)?),
        "nip" => value_result(notification_item_plan(&request)?),
        "cfp2" => value_result(completion_final_plan(&request)?),
        "fhs" => value_result(fold_history_steps(&request)?),
        "str" => value_result(started_task_reports(&request)?),
        "sdp" => value_result(streaming_delta_plan(&request)?),
        "cup" => value_result(context_usage_plan(&request)?),
        "cip" => value_result(cancel_interrupt_plan(&request)?),
        "rcp" => value_result(refusal_classify_plan(&request)?),
        "qhs" => quiet_hold_state_plan(&request),
        "sor" => self_started_origin_record(&request),
        "sog" => self_started_origin_get(&request),
        "rsp" => request_search_plan(&request),
        "ler" => last_event_at_record(&request),
        "leg" => last_event_at_get(&request),
        "lef" => last_event_at_forget(&request),
        "asd" => value_result(apply_subagents_decision(&request)?),
        "dsw" => value_result(drop_skipped_welcome_reply(&request)?),
        "frd" => value_result(finish_result_decision(&request)?),
        "ttp" => value_result(turn_timing_plan(&request)?),
        "qep" => value_result(quiet_end_plan(&request)?),
        "chp" => value_result(compaction_handoff_plan(&request)?),
        "uwp" => value_result(usage_window_plan(&request)?),
        "ern" => value_result(empty_result_note(&request)?),
        _ => Err(invalid()),
    }
}
