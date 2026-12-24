use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

const IDLE_TURN_LIMIT: i64 = 2;
const ORIGIN_COUNTS_KEPT: usize = 200;

static INSTANCES: LazyLock<Mutex<HashMap<u64, PlanState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, PlanState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(|character: char| character.is_whitespace() || character == '\u{feff}')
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

fn optional_text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn bool_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn number_field(input: &Map<String, Value>, key: &str) -> Result<i64, String> {
    input.get(key).and_then(Value::as_i64).ok_or_else(invalid)
}

fn string_list(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let values = input.get(key).and_then(Value::as_array).ok_or_else(invalid)?;
    values
        .iter()
        .map(|value| value.as_str().map(str::to_string).ok_or_else(invalid))
        .collect()
}

fn evidence_list(input: &Map<String, Value>) -> Result<Vec<Option<String>>, String> {
    let Some(values) = input.get("evidence") else {
        return Ok(Vec::new());
    };
    let values = values.as_array().ok_or_else(invalid)?;
    Ok(values
        .iter()
        .map(|value| value.as_str().map(str::to_string))
        .collect())
}

#[derive(Clone)]
struct Count {
    current: i64,
    limit: i64,
    last: bool,
}

impl Count {
    fn value(&self) -> Value {
        json!({
            "current": self.current,
            "limit": self.limit,
            "last": self.last,
        })
    }

    fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            current: value.get("current")?.as_i64()?,
            limit: value.get("limit")?.as_i64()?,
            last: value.get("last")?.as_bool()?,
        })
    }
}

fn shown_count(count: i64, limit: i64, idle_turns: i64) -> Count {
    let current = count + 1;
    Count {
        current,
        limit,
        last: current >= limit || idle_turns >= IDLE_TURN_LIMIT,
    }
}

fn count_with_kind(kind: &str, count: &Count) -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String(kind.to_string()));
    result.insert("current".to_string(), Value::from(count.current));
    result.insert("limit".to_string(), Value::from(count.limit));
    result.insert("last".to_string(), Value::Bool(count.last));
    Value::Object(result)
}

fn step_key(step: &Value) -> Result<String, String> {
    let key = Value::Array(vec![
        step.get("text").cloned().unwrap_or(Value::Null),
        step.get("status").cloned().unwrap_or(Value::Null),
    ]);
    serde_json::to_string(&key).map_err(|_| invalid())
}

fn open_steps(plan: &Value, earlier_steps: &HashSet<String>) -> Result<Vec<Value>, String> {
    if plan.is_null() {
        return Ok(Vec::new());
    }
    let steps = plan.get("steps").and_then(Value::as_array).ok_or_else(invalid)?;
    let mut open = Vec::new();
    for step in steps {
        if step.get("status").and_then(Value::as_str) == Some("completed") {
            continue;
        }
        if earlier_steps.contains(&step_key(step)?) {
            continue;
        }
        open.push(step.clone());
    }
    Ok(open)
}

fn earlier_steps_from(input: &Map<String, Value>) -> Result<HashSet<String>, String> {
    let Some(plan) = input.get("earlierPlan") else {
        return Ok(HashSet::new());
    };
    if plan.is_null() {
        return Ok(HashSet::new());
    }
    let Some(steps) = plan.get("steps").and_then(Value::as_array) else {
        return Ok(HashSet::new());
    };
    let mut earlier = HashSet::new();
    for step in steps {
        if step.get("status").and_then(Value::as_str) != Some("completed") {
            earlier.insert(step_key(step)?);
        }
    }
    Ok(earlier)
}

fn open_signature(open: &[Value]) -> Result<String, String> {
    let keys: Vec<String> = open.iter().map(step_key).collect::<Result<_, _>>()?;
    serde_json::to_string(&keys).map_err(|_| invalid())
}

fn resolved_plan(input: &Map<String, Value>, chained: bool, previous: Option<&Chain>) -> Value {
    if let Some(plan) = input.get("plan").filter(|value| !value.is_null()) {
        return plan.clone();
    }
    if chained && let Some(previous) = previous {
        return previous.plan.clone();
    }
    Value::Null
}

fn plan_truthy(plan: &Value) -> bool {
    !plan.is_null()
}

fn stopped_before(answer: &str) -> Result<bool, String> {
    let result = openbot_plan_continuation::run(json!({
        "op": "stoppedBeforeNextStep",
        "text": answer,
    }))?;
    result.get("value").and_then(Value::as_bool).ok_or_else(invalid)
}

fn consider_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let chained = bool_field(input, "chained")?;
    let previous_kind = optional_text(input, "previousKind");
    let previous_open_steps = optional_text(input, "previousOpenSteps");
    let previous_answer = optional_text(input, "previousAnswer");
    let previous_idle_turns = number_field(input, "previousIdleTurns")?;
    let previous_evidence: HashSet<String> = input
        .get("previousEvidence")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    let turn_evidence = input.get("turnEvidence").and_then(Value::as_array).ok_or_else(invalid)?;
    let count = number_field(input, "count")?;
    let limit = number_field(input, "limit")?;
    let open_count = number_field(input, "openCount")?;
    let open_signature = text_field(input, "openSignature")?;
    let answer = text_field(input, "answer")?;
    let input_worked = bool_field(input, "inputWorked")?;
    let mode = text_field(input, "mode")?;
    let stopped_before = bool_field(input, "stoppedBefore")?;
    let next_step_not_false = bool_field(input, "nextStepNotFalse")?;

    let repeats_evidence = chained
        && previous_kind == Some("finishCheck")
        && !turn_evidence.is_empty()
        && turn_evidence
            .iter()
            .all(|item| item.as_str().is_some_and(|key| previous_evidence.contains(key)));
    let worked = input_worked && !repeats_evidence;
    let steps_moved = chained && previous_open_steps != Some(open_signature);
    let progressed = steps_moved
        || (worked && !(chained && !answer.is_empty() && previous_answer == Some(answer)));
    let idle_turns = if progressed {
        0
    } else {
        (if chained { previous_idle_turns } else { 0 }) + 1
    };
    let may_repeat = idle_turns <= IDLE_TURN_LIMIT;

    if chained
        && previous_kind == Some("finishCheck")
        && !worked
        && open_count == 0
        && !answer.is_empty()
        && !stopped_before
    {
        return Ok(check_at_limit(chained, mode, idle_turns, worked, progressed));
    }

    if count >= limit {
        if chained && open_count > 0 {
            return Ok(json!({
                "outcome": "stopped",
                "idleTurns": idle_turns,
                "worked": worked,
                "progressed": progressed,
            }));
        }
        return Ok(check_at_limit(chained, mode, idle_turns, worked, progressed));
    }

    if open_count > 0 && mode != "only" {
        if chained
            && previous_kind != Some("nextStep")
            && previous_kind != Some("finishCheck")
            && !progressed
        {
            return Ok(json!({
                "outcome": "stopped",
                "idleTurns": idle_turns,
                "worked": worked,
                "progressed": progressed,
            }));
        }
        return Ok(json!({
            "outcome": "continue",
            "kind": "plan",
            "shown": shown_count(count, limit, 0).value(),
            "idleTurns": idle_turns,
            "worked": worked,
            "progressed": progressed,
        }));
    }

    if mode != "only" && next_step_not_false && may_repeat && stopped_before {
        return Ok(json!({
            "outcome": "continue",
            "kind": "nextStep",
            "shown": shown_count(count, limit, idle_turns).value(),
            "idleTurns": idle_turns,
            "worked": worked,
            "progressed": progressed,
        }));
    }

    if mode != "no" && may_repeat {
        return Ok(json!({
            "outcome": "check",
            "keepMode": "checkNormal",
            "keepShownKind": "computed",
            "shown": shown_count(count, limit, idle_turns).value(),
            "idleTurns": idle_turns,
            "worked": worked,
            "progressed": progressed,
        }));
    }

    Ok(check_at_limit(chained, mode, idle_turns, worked, progressed))
}

fn check_at_limit(chained: bool, mode: &str, idle_turns: i64, worked: bool, progressed: bool) -> Value {
    if !chained || mode == "no" {
        return json!({
            "outcome": "null",
            "idleTurns": idle_turns,
            "worked": worked,
            "progressed": progressed,
        });
    }
    json!({
        "outcome": "check",
        "keepMode": "checkFinal",
        "keepShownKind": "previous",
        "idleTurns": idle_turns,
        "worked": worked,
        "progressed": progressed,
    })
}

fn after_finish_check_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let has_chain = bool_field(input, "hasChain")?;
    let chain_kind = optional_text(input, "chainKind");
    let has_gap = bool_field(input, "hasGap")?;
    let is_final = bool_field(input, "isFinal")?;
    let count = number_field(input, "count")?;
    let limit = number_field(input, "limit")?;
    let idle_turns = number_field(input, "idleTurns")?;

    if !has_chain || chain_kind != Some("finishCheck") || has_gap || is_final {
        let outcome = if has_chain && is_final { "limitReached" } else { "null" };
        return Ok(json!({
            "outcome": outcome,
        }));
    }

    Ok(json!({
        "outcome": "continue",
        "count": count + 1,
        "shown": shown_count(count, limit, idle_turns).value(),
    }))
}

fn after_failure_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let count = number_field(input, "count")?;
    let limit = number_field(input, "limit")?;
    let chained = bool_field(input, "chained")?;
    let previous_failure_continued = bool_field(input, "previousFailureContinued")?;
    let allowed = count < limit && !(chained && previous_failure_continued);
    Ok(json!({ "allowed": allowed }))
}

fn claim_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let chain_present = bool_field(input, "chainPresent")?;
    let delivery_included = bool_field(input, "deliveryIncluded")?;
    let others_queued = bool_field(input, "othersQueued")?;
    let chain_kind = optional_text(input, "chainKind");
    let gap_present = bool_field(input, "gapPresent")?;
    let has_plan = bool_field(input, "hasPlan")?;
    if !chain_present || !delivery_included || others_queued {
        return Ok(json!({ "action": "none" }));
    }
    let action = match chain_kind {
        Some("compaction") => "compaction",
        Some("providerExit") => "providerExit",
        Some("finishCheck") if gap_present => "finishCheck",
        Some("plan") if has_plan => "plan",
        _ => "nextStep",
    };
    Ok(json!({ "action": action }))
}

fn delivery_prompt(op: &str, fields: Value) -> Result<String, String> {
    let mut request = fields.as_object().cloned().ok_or_else(invalid)?;
    request.insert("op".to_string(), Value::String(op.to_string()));
    let result = openbot_delivery_prompts::run(Value::Object(request))?;
    result
        .get("value")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(invalid)
}

fn plan_prompt(plan: &Value, earlier_steps: &HashSet<String>, position: &Count) -> Result<String, String> {
    let steps = open_steps(plan, earlier_steps)?;
    delivery_prompt(
        "planContinuation",
        json!({ "steps": steps, "position": position.value() }),
    )
}

fn finish_check_prompt(gap: &str, position: &Count) -> Result<String, String> {
    delivery_prompt(
        "finishCheckContinuation",
        json!({ "gap": gap, "position": position.value() }),
    )
}

fn next_step_prompt(position: &Count) -> Result<String, String> {
    delivery_prompt("nextStepContinuation", json!({ "position": position.value() }))
}

fn compaction_prompt() -> Result<String, String> {
    delivery_prompt("compactionContinuation", json!({}))
}

fn provider_exit_prompt() -> Result<String, String> {
    delivery_prompt("providerExitContinuation", json!({}))
}

fn earlier_plan(turn_id: &str, plan_type: &str, messages: &[Value]) -> Result<Value, String> {
    for item in messages.iter().rev() {
        let message = object(item)?;
        let message_turn = text_field(message, "turnId")?;
        if message_turn == turn_id {
            continue;
        }
        if message.get("stopped").and_then(Value::as_bool) == Some(true) {
            return Ok(Value::Null);
        }
        if message.get("itemType").and_then(Value::as_str) == Some(plan_type) {
            return Ok(match message.get("plan") {
                Some(value) if !value.is_null() => value.clone(),
                _ => Value::Null,
            });
        }
    }
    Ok(Value::Null)
}

#[derive(Clone)]
struct Chain {
    delivery_ids: HashSet<String>,
    count: i64,
    kind: String,
    shown: Count,
    idle_turns: i64,
    answer: String,
    gap: Option<String>,
    earlier_gaps: Vec<String>,
    final_: bool,
    failure_continued: bool,
    plan: Value,
    open_steps: String,
    earlier_steps: HashSet<String>,
    evidence: HashSet<String>,
    origin: Option<String>,
}

struct PlanState {
    limit: i64,
    chains: HashMap<String, Chain>,
    origin_counts: IndexMap<String, i64>,
}

impl PlanState {
    fn new(limit: i64) -> Self {
        Self {
            limit,
            chains: HashMap::new(),
            origin_counts: IndexMap::new(),
        }
    }

    fn origin_count(&self, lane: &str, origin: Option<&str>) -> i64 {
        let Some(origin) = origin else {
            return 0;
        };
        self.origin_counts
            .get(&format!("{lane}\u{0}{origin}"))
            .copied()
            .unwrap_or(0)
    }

    fn keep(&mut self, lane: String, chain: Chain) {
        let origin = chain.origin.clone();
        let count = chain.count;
        self.chains.insert(lane.clone(), chain);
        let Some(origin) = origin else {
            return;
        };
        let key = format!("{lane}\u{0}{origin}");
        self.origin_counts.shift_remove(&key);
        self.origin_counts.insert(key, count);
        while self.origin_counts.len() > ORIGIN_COUNTS_KEPT {
            self.origin_counts.shift_remove_index(0);
        }
    }

    fn consider(&mut self, value: &Value) -> Result<Value, String> {
        let input = object(value)?;
        let agent_id = text_field(input, "agentId")?;
        let task_id = optional_text(input, "taskId");
        let lane = lane_key(agent_id, task_id);
        let previous = self.chains.remove(&lane);
        let delivery_ids = string_list(input, "deliveryIds")?;
        let chained = previous
            .as_ref()
            .is_some_and(|previous| !delivery_ids.is_empty() && delivery_ids.iter().any(|id| previous.delivery_ids.contains(id)));
        let plan = resolved_plan(input, chained, previous.as_ref());
        let earlier_steps = if chained {
            previous.as_ref().map_or_else(HashSet::new, |previous| previous.earlier_steps.clone())
        } else {
            earlier_steps_from(input)?
        };
        let count = if chained {
            previous.as_ref().map_or(0, |previous| previous.count)
        } else {
            self.origin_count(&lane, optional_text(input, "origin"))
        };
        let open = open_steps(&plan, &earlier_steps)?;
        let open_signature = open_signature(&open)?;
        let answer = js_trim(optional_text(input, "answer").unwrap_or("")).to_string();
        let earlier_evidence = if chained {
            previous.as_ref().map_or_else(HashSet::new, |previous| previous.evidence.clone())
        } else {
            HashSet::new()
        };
        let mut evidence = earlier_evidence.clone();
        for key in evidence_list(input)?.into_iter().flatten() {
            evidence.insert(key);
        }
        let earlier_gaps = if chained {
            previous.as_ref().map_or_else(Vec::new, |previous| previous.earlier_gaps.clone())
        } else {
            Vec::new()
        };
        let mode = optional_text(input, "finishCheck").unwrap_or("no");
        let stopped_before = stopped_before(optional_text(input, "answer").unwrap_or(""))?;
        let previous_kind = if chained {
            previous.as_ref().map(|previous| previous.kind.as_str())
        } else {
            None
        };
        let previous_open_steps = if chained {
            previous.as_ref().map(|previous| previous.open_steps.as_str())
        } else {
            None
        };
        let previous_answer = if chained {
            previous.as_ref().map(|previous| previous.answer.as_str())
        } else {
            None
        };
        let previous_idle_turns = if chained {
            previous.as_ref().map_or(0, |previous| previous.idle_turns)
        } else {
            0
        };
        let turn_evidence = evidence_list(input)?;
        let input_worked = bool_field(input, "worked")?;
        let next_step_not_false = input.get("nextStep").and_then(Value::as_bool) != Some(false);
        let mut decision_input = Map::new();
        decision_input.insert("chained".to_string(), Value::Bool(chained));
        decision_input.insert(
            "previousKind".to_string(),
            previous_kind.map_or(Value::Null, |kind| Value::String(kind.to_string())),
        );
        decision_input.insert(
            "previousOpenSteps".to_string(),
            previous_open_steps.map_or(Value::Null, |steps| Value::String(steps.to_string())),
        );
        decision_input.insert(
            "previousAnswer".to_string(),
            previous_answer.map_or(Value::Null, |answer| Value::String(answer.to_string())),
        );
        decision_input.insert("previousIdleTurns".to_string(), Value::from(previous_idle_turns));
        decision_input.insert(
            "previousEvidence".to_string(),
            Value::Array(earlier_evidence.iter().cloned().map(Value::String).collect()),
        );
        decision_input.insert(
            "turnEvidence".to_string(),
            Value::Array(
                turn_evidence
                    .into_iter()
                    .map(|value| value.map_or(Value::Null, Value::String))
                    .collect(),
            ),
        );
        decision_input.insert("count".to_string(), Value::from(count));
        decision_input.insert("limit".to_string(), Value::from(self.limit));
        decision_input.insert("openCount".to_string(), Value::from(open.len()));
        decision_input.insert("openSignature".to_string(), Value::String(open_signature.clone()));
        decision_input.insert("answer".to_string(), Value::String(answer.clone()));
        decision_input.insert("inputWorked".to_string(), Value::Bool(input_worked));
        decision_input.insert("mode".to_string(), Value::String(mode.to_string()));
        decision_input.insert("stoppedBefore".to_string(), Value::Bool(stopped_before));
        decision_input.insert("nextStepNotFalse".to_string(), Value::Bool(next_step_not_false));
        let decision = consider_decision(&decision_input)?;
        let outcome = text_field(decision.as_object().ok_or_else(invalid)?, "outcome")?;
        let origin = optional_text(input, "origin").map(str::to_string);
        match outcome {
            "null" => Ok(Value::Null),
            "stopped" => Ok(json!({ "kind": "stopped" })),
            "check" => {
                let decision = decision.as_object().ok_or_else(invalid)?;
                let keep_mode = optional_text(decision, "keepMode");
                let idle_turns = number_field(decision, "idleTurns")?;
                if keep_mode == Some("checkFinal") && let Some(previous) = previous.as_ref() {
                    let chain = Chain {
                        delivery_ids: delivery_ids.into_iter().collect(),
                        count,
                        kind: "finishCheck".to_string(),
                        shown: previous.shown.clone(),
                        idle_turns,
                        answer,
                        gap: None,
                        earlier_gaps: earlier_gaps.clone(),
                        final_: true,
                        failure_continued: previous.failure_continued,
                        plan,
                        open_steps: open_signature,
                        earlier_steps,
                        evidence,
                        origin,
                    };
                    self.keep(lane, chain);
                } else if keep_mode == Some("checkNormal") {
                    let shown = decision
                        .get("shown")
                        .and_then(Count::parse)
                        .unwrap_or_else(|| shown_count(count, self.limit, idle_turns));
                    let chain = Chain {
                        delivery_ids: delivery_ids.into_iter().collect(),
                        count,
                        kind: "finishCheck".to_string(),
                        shown,
                        idle_turns,
                        answer,
                        gap: None,
                        earlier_gaps: earlier_gaps.clone(),
                        final_: false,
                        failure_continued: chained && previous.as_ref().is_some_and(|previous| previous.failure_continued),
                        plan,
                        open_steps: open_signature,
                        earlier_steps,
                        evidence,
                        origin,
                    };
                    self.keep(lane, chain);
                }
                Ok(json!({
                    "kind": "check",
                    "continuations": count,
                    "earlierGaps": earlier_gaps,
                }))
            }
            _ => {
                let decision = decision.as_object().ok_or_else(invalid)?;
                let kind = if optional_text(decision, "kind") == Some("plan") { "plan" } else { "nextStep" };
                let idle_turns = number_field(decision, "idleTurns")?;
                let shown = decision
                    .get("shown")
                    .and_then(Count::parse)
                    .unwrap_or_else(|| shown_count(count, self.limit, if kind == "plan" { 0 } else { idle_turns }));
                let chain = Chain {
                    delivery_ids: delivery_ids.into_iter().collect(),
                    count: count + 1,
                    kind: kind.to_string(),
                    shown: shown.clone(),
                    idle_turns,
                    answer,
                    gap: None,
                    earlier_gaps,
                    final_: false,
                    failure_continued: chained && previous.as_ref().is_some_and(|previous| previous.failure_continued),
                    plan,
                    open_steps: open_signature,
                    earlier_steps,
                    evidence,
                    origin,
                };
                self.keep(lane, chain);
                Ok(count_with_kind(kind, &shown))
            }
        }
    }

    fn after_finish_check(&mut self, value: &Value) -> Result<Value, String> {
        let input = object(value)?;
        let lane = lane_key(text_field(input, "agentId")?, optional_text(input, "taskId"));
        let gap = text_field(input, "gap")?.to_string();
        let chain = self.chains.get(&lane).cloned();
        let mut decision_input = Map::new();
        decision_input.insert("hasChain".to_string(), Value::Bool(chain.is_some()));
        decision_input.insert(
            "chainKind".to_string(),
            chain
                .as_ref()
                .map_or(Value::Null, |chain| Value::String(chain.kind.clone())),
        );
        decision_input.insert(
            "hasGap".to_string(),
            Value::Bool(chain.as_ref().is_some_and(|chain| chain.gap.is_some())),
        );
        decision_input.insert(
            "isFinal".to_string(),
            Value::Bool(chain.as_ref().is_some_and(|chain| chain.final_)),
        );
        decision_input.insert(
            "count".to_string(),
            Value::from(chain.as_ref().map_or(0, |chain| chain.count)),
        );
        decision_input.insert("limit".to_string(), Value::from(self.limit));
        decision_input.insert(
            "idleTurns".to_string(),
            Value::from(chain.as_ref().map_or(0, |chain| chain.idle_turns)),
        );
        let decision = after_finish_check_decision(&decision_input)?;
        let decision = decision.as_object().ok_or_else(invalid)?;
        let outcome = text_field(decision, "outcome")?;
        let Some(mut chain) = chain else {
            return Ok(if outcome == "limitReached" {
                json!({ "kind": "limitReached" })
            } else {
                Value::Null
            });
        };
        if outcome != "continue" {
            self.chains.remove(&lane);
            return Ok(if outcome == "limitReached" {
                json!({ "kind": "limitReached" })
            } else {
                Value::Null
            });
        }
        let shown = decision
            .get("shown")
            .and_then(Count::parse)
            .unwrap_or_else(|| shown_count(chain.count, self.limit, chain.idle_turns));
        chain.count = decision.get("count").and_then(Value::as_i64).unwrap_or(chain.count + 1);
        chain.gap = Some(gap.clone());
        chain.earlier_gaps.push(gap);
        chain.shown = shown.clone();
        self.keep(lane, chain);
        Ok(count_with_kind("finishCheck", &shown))
    }

    fn waits_for_check(&self, value: &Value) -> Result<bool, String> {
        let input = object(value)?;
        let lane = lane_key(text_field(input, "agentId")?, optional_text(input, "taskId"));
        Ok(self
            .chains
            .get(&lane)
            .is_some_and(|chain| chain.kind == "finishCheck" && chain.gap.is_none()))
    }

    fn after_failure(&mut self, kind: &str, value: &Value) -> Result<Value, String> {
        let input = object(value)?;
        let lane = lane_key(text_field(input, "agentId")?, optional_text(input, "taskId"));
        let previous = self.chains.remove(&lane);
        let delivery_ids = string_list(input, "deliveryIds")?;
        let chained = previous
            .as_ref()
            .is_some_and(|previous| delivery_ids.iter().any(|id| previous.delivery_ids.contains(id)));
        let count = if chained {
            previous.as_ref().map_or(0, |previous| previous.count)
        } else {
            0
        };
        let mut decision_input = Map::new();
        decision_input.insert("count".to_string(), Value::from(count));
        decision_input.insert("limit".to_string(), Value::from(self.limit));
        decision_input.insert("chained".to_string(), Value::Bool(chained));
        decision_input.insert(
            "previousFailureContinued".to_string(),
            Value::Bool(previous.as_ref().is_some_and(|previous| previous.failure_continued)),
        );
        let decision = after_failure_decision(&decision_input)?;
        if decision.get("allowed").and_then(Value::as_bool) != Some(true) {
            return Ok(Value::Null);
        }
        let plan = resolved_plan(input, chained, previous.as_ref());
        let earlier_steps = if chained {
            previous.as_ref().map_or_else(HashSet::new, |previous| previous.earlier_steps.clone())
        } else {
            earlier_steps_from(input)?
        };
        let open = open_steps(&plan, &earlier_steps)?;
        let shown = Count {
            current: 1,
            limit: 1,
            last: true,
        };
        let chain = Chain {
            delivery_ids: delivery_ids.into_iter().collect(),
            count: count + 1,
            kind: kind.to_string(),
            shown: shown.clone(),
            idle_turns: if chained {
                previous.as_ref().map_or(0, |previous| previous.idle_turns)
            } else {
                0
            },
            answer: if chained {
                previous.as_ref().map_or_else(String::new, |previous| previous.answer.clone())
            } else {
                String::new()
            },
            gap: None,
            earlier_gaps: if chained {
                previous.as_ref().map_or_else(Vec::new, |previous| previous.earlier_gaps.clone())
            } else {
                Vec::new()
            },
            final_: false,
            failure_continued: true,
            plan,
            open_steps: open_signature(&open)?,
            earlier_steps,
            evidence: if chained {
                previous.as_ref().map_or_else(HashSet::new, |previous| previous.evidence.clone())
            } else {
                HashSet::new()
            },
            origin: None,
        };
        self.keep(lane, chain);
        Ok(count_with_kind(kind, &shown))
    }

    fn claim(&mut self, value: &Value) -> Result<Value, String> {
        let input = object(value)?;
        let lane = lane_key(text_field(input, "agentId")?, optional_text(input, "taskId"));
        let delivery_id = text_field(input, "deliveryId")?;
        let others_queued = bool_field(input, "othersQueued")?;
        let chain = self.chains.get(&lane).cloned();
        let mut decision_input = Map::new();
        decision_input.insert("chainPresent".to_string(), Value::Bool(chain.is_some()));
        decision_input.insert(
            "deliveryIncluded".to_string(),
            Value::Bool(chain.as_ref().is_some_and(|chain| chain.delivery_ids.contains(delivery_id))),
        );
        decision_input.insert("othersQueued".to_string(), Value::Bool(others_queued));
        decision_input.insert(
            "chainKind".to_string(),
            chain
                .as_ref()
                .map_or(Value::Null, |chain| Value::String(chain.kind.clone())),
        );
        decision_input.insert(
            "gapPresent".to_string(),
            Value::Bool(chain.as_ref().is_some_and(|chain| chain.gap.is_some())),
        );
        decision_input.insert("hasPlan".to_string(), Value::Bool(chain.is_some()));
        let decision = claim_decision(&decision_input)?;
        let action = decision.get("action").and_then(Value::as_str).ok_or_else(invalid)?;
        if action == "none" {
            self.chains.remove(&lane);
            return Ok(Value::Null);
        }
        let Some(chain) = chain else {
            return Ok(Value::Null);
        };
        let has_plan = plan_truthy(&chain.plan);
        let prompt = match action {
            "compaction" => Some(compaction_prompt()?),
            "providerExit" => Some(provider_exit_prompt()?),
            "finishCheck" => match chain.gap.as_deref() {
                Some(gap) => Some(finish_check_prompt(gap, &chain.shown)?),
                None => None,
            },
            "plan" if has_plan => Some(plan_prompt(&chain.plan, &chain.earlier_steps, &chain.shown)?),
            "nextStep" => Some(next_step_prompt(&chain.shown)?),
            _ => None,
        };
        let prompt = match prompt {
            Some(prompt) => prompt,
            None => match chain.kind.as_str() {
                "compaction" => compaction_prompt()?,
                "providerExit" => provider_exit_prompt()?,
                "finishCheck" => match chain.gap.as_deref() {
                    Some(gap) => finish_check_prompt(gap, &chain.shown)?,
                    None => next_step_prompt(&chain.shown)?,
                },
                "plan" if has_plan => plan_prompt(&chain.plan, &chain.earlier_steps, &chain.shown)?,
                _ => next_step_prompt(&chain.shown)?,
            },
        };
        Ok(Value::String(prompt))
    }

    fn cancel(&mut self, value: &Value) -> Result<Value, String> {
        let input = object(value)?;
        let agent_id = text_field(input, "agentId")?;
        if bool_field(input, "hasTaskId")? {
            self.chains.remove(&lane_key(agent_id, optional_text(input, "taskId")));
            return Ok(Value::Null);
        }
        let prefix = format!("{agent_id}\u{0}");
        self.chains
            .retain(|key, _| key != agent_id && !key.starts_with(&prefix));
        Ok(Value::Null)
    }

    fn dispose(&mut self) {
        self.chains.clear();
        self.origin_counts.clear();
    }
}

fn lane_key(agent_id: &str, task_id: Option<&str>) -> String {
    match task_id {
        Some(task_id) => format!("{agent_id}\u{0}{task_id}"),
        None => agent_id.to_string(),
    }
}

fn static_plan_op(request: &Value, op: &str) -> Result<Value, String> {
    let mut request = object(request)?.clone();
    request.insert("op".to_string(), Value::String(op.to_string()));
    openbot_plan_continuation::run(Value::Object(request))
}

fn continuation_plan(request: &Value) -> Result<Value, String> {
    let result = static_plan_op(request, "continuationPlan")?;
    let plan = result.get("value").cloned().unwrap_or(Value::Null);
    if plan.is_null() {
        return value_result(Value::Null);
    }
    if plan.get("steps").is_some_and(Value::is_array) {
        return value_result(plan);
    }
    Err(invalid())
}

fn earlier_plan_op(request: &Value) -> Result<Value, String> {
    let input = object(request.get("input").ok_or_else(invalid)?)?;
    let turn_id = text_field(input, "turnId")?;
    let plan_type = text_field(input, "planType")?;
    let messages = input.get("messages").and_then(Value::as_array).ok_or_else(invalid)?;
    value_result(earlier_plan(turn_id, plan_type, messages)?)
}

fn earlier_plan_of(request: &Value) -> Result<Value, String> {
    let input = object(request.get("input").ok_or_else(invalid)?)?;
    let turn_id = text_field(input, "turnId")?;
    let plan_type = text_field(input, "planType")?;
    let continuation_type = text_field(input, "continuationType")?;
    let stopped_suffix = text_field(input, "stoppedSuffix")?;
    let messages = input.get("messages").and_then(Value::as_array).ok_or_else(invalid)?;
    let mapped: Vec<Value> = messages
        .iter()
        .map(|message| {
            let item_type = message.get("itemType").and_then(Value::as_str).unwrap_or("");
            let stopped = message.get("author").and_then(Value::as_str) == Some("system")
                && message.get("source").and_then(Value::as_str) == Some("system")
                && message.get("status").and_then(Value::as_str) == Some("completed")
                && item_type == continuation_type
                && message
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| id.ends_with(stopped_suffix));
            json!({
                "turnId": message.get("turnId").and_then(Value::as_str).unwrap_or(""),
                "itemType": item_type,
                "stopped": stopped,
                "plan": message.get("plan").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    value_result(earlier_plan(turn_id, plan_type, &mapped)?)
}

fn call(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let method = text_field(input, "method")?;
    let payload = input.get("input").cloned().unwrap_or(Value::Null);
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match method {
        "consider" => state.consider(&payload)?,
        "afterFinishCheck" => state.after_finish_check(&payload)?,
        "waitsForCheck" => Value::Bool(state.waits_for_check(&payload)?),
        "afterFailedCompaction" => state.after_failure("compaction", &payload)?,
        "afterProviderExit" => state.after_failure("providerExit", &payload)?,
        "claim" => state.claim(&payload)?,
        "cancel" => state.cancel(&payload)?,
        "dispose" => {
            state.dispose();
            Value::Null
        }
        "limit" => Value::from(state.limit),
        _ => return Err(invalid()),
    };
    value_result(value)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    match op {
        "planContinuation.create" => {
            let limit = number_field(input, "limit")?;
            let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
            instances()?.insert(instance, PlanState::new(limit));
            value_result(json!({ "instance": instance }))
        }
        "planContinuation.call" => call(&request),
        "planContinuation.drop" => {
            let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
            instances()?.remove(&instance);
            value_result(Value::Null)
        }
        "planContinuation.waitsForUser" => static_plan_op(&request, "waitsForUser"),
        "planContinuation.stoppedBeforeNextStep" => static_plan_op(&request, "stoppedBeforeNextStep"),
        "planContinuation.leavesWorkUndone" => static_plan_op(&request, "leavesWorkUndone"),
        "planContinuation.continuationPlan" => continuation_plan(&request),
        "planContinuation.earlierPlan" => earlier_plan_op(&request),
        "planContinuation.earlierPlanOf" => earlier_plan_of(&request),
        "planContinuation.hasEarlierChat" => value_result(Value::Bool(
            bool_field(input, "hasReset")? && number_field(input, "count")? > 0,
        )),
        _ => Err(invalid()),
    }
}
