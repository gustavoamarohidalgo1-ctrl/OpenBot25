use serde_json::{Value, json};
use std::collections::HashSet;
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

const IDLE_TURN_LIMIT: i64 = 2;

fn shown_count(count: i64, limit: i64, idle_turns: i64) -> Value {
    let current = count + 1;
    json!({
        "current": current,
        "limit": limit,
        "last": current >= limit || idle_turns >= IDLE_TURN_LIMIT,
    })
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

fn run_consider(request: &Value) -> Option<Value> {
    let chained = request.get("chained")?.as_bool()?;
    let previous_kind = request.get("previousKind").and_then(Value::as_str);
    let previous_open_steps = request.get("previousOpenSteps").and_then(Value::as_str);
    let previous_answer = request.get("previousAnswer").and_then(Value::as_str);
    let previous_idle_turns = request.get("previousIdleTurns")?.as_i64()?;
    let previous_evidence: HashSet<&str> = request
        .get("previousEvidence")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let turn_evidence = request.get("turnEvidence")?.as_array()?;
    let count = request.get("count")?.as_i64()?;
    let limit = request.get("limit")?.as_i64()?;
    let open_count = request.get("openCount")?.as_i64()?;
    let open_signature = request.get("openSignature")?.as_str()?;
    let answer = request.get("answer")?.as_str()?;
    let input_worked = request.get("inputWorked")?.as_bool()?;
    let mode = request.get("mode")?.as_str()?;
    let stopped_before = request.get("stoppedBefore")?.as_bool()?;
    let next_step_not_false = request.get("nextStepNotFalse")?.as_bool()?;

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
        return Some(check_at_limit(chained, mode, idle_turns, worked, progressed));
    }

    if count >= limit {
        if chained && open_count > 0 {
            return Some(json!({
                "outcome": "stopped",
                "idleTurns": idle_turns,
                "worked": worked,
                "progressed": progressed,
            }));
        }
        return Some(check_at_limit(chained, mode, idle_turns, worked, progressed));
    }

    if open_count > 0 && mode != "only" {
        if chained
            && previous_kind != Some("nextStep")
            && previous_kind != Some("finishCheck")
            && !progressed
        {
            return Some(json!({
                "outcome": "stopped",
                "idleTurns": idle_turns,
                "worked": worked,
                "progressed": progressed,
            }));
        }
        return Some(json!({
            "outcome": "continue",
            "kind": "plan",
            "shown": shown_count(count, limit, 0),
            "idleTurns": idle_turns,
            "worked": worked,
            "progressed": progressed,
        }));
    }

    if mode != "only" && next_step_not_false && may_repeat && stopped_before {
        return Some(json!({
            "outcome": "continue",
            "kind": "nextStep",
            "shown": shown_count(count, limit, idle_turns),
            "idleTurns": idle_turns,
            "worked": worked,
            "progressed": progressed,
        }));
    }

    if mode != "no" && may_repeat {
        return Some(json!({
            "outcome": "check",
            "keepMode": "checkNormal",
            "keepShownKind": "computed",
            "shown": shown_count(count, limit, idle_turns),
            "idleTurns": idle_turns,
            "worked": worked,
            "progressed": progressed,
        }));
    }

    Some(check_at_limit(chained, mode, idle_turns, worked, progressed))
}

fn run_after_finish_check(request: &Value) -> Option<Value> {
    let has_chain = request.get("hasChain")?.as_bool()?;
    let chain_kind = request.get("chainKind").and_then(Value::as_str);
    let has_gap = request.get("hasGap")?.as_bool()?;
    let is_final = request.get("isFinal")?.as_bool()?;
    let count = request.get("count")?.as_i64()?;
    let limit = request.get("limit")?.as_i64()?;
    let idle_turns = request.get("idleTurns")?.as_i64()?;

    if !has_chain || chain_kind != Some("finishCheck") || has_gap || is_final {
        return Some(json!({
            "outcome": if has_chain && is_final { "limitReached" } else { "null" },
        }));
    }

    Some(json!({
        "outcome": "continue",
        "count": count + 1,
        "shown": shown_count(count, limit, idle_turns),
    }))
}

fn run_after_failure(request: &Value) -> Option<Value> {
    let count = request.get("count")?.as_i64()?;
    let limit = request.get("limit")?.as_i64()?;
    let chained = request.get("chained")?.as_bool()?;
    let previous_failure_continued = request.get("previousFailureContinued")?.as_bool()?;
    let allowed = count < limit && !(chained && previous_failure_continued);
    Some(json!({ "allowed": allowed }))
}

fn run_claim(request: &Value) -> Option<Value> {
    let chain_present = request.get("chainPresent")?.as_bool()?;
    let delivery_included = request.get("deliveryIncluded")?.as_bool()?;
    let others_queued = request.get("othersQueued")?.as_bool()?;
    let chain_kind = request.get("chainKind").and_then(Value::as_str);
    let gap_present = request.get("gapPresent")?.as_bool()?;
    let has_plan = request.get("hasPlan")?.as_bool()?;
    if !chain_present || !delivery_included || others_queued {
        return Some(json!({ "action": "none" }));
    }
    let action = match chain_kind {
        Some("compaction") => "compaction",
        Some("providerExit") => "providerExit",
        Some("finishCheck") if gap_present => "finishCheck",
        Some("plan") if has_plan => "plan",
        _ => "nextStep",
    };
    Some(json!({ "action": action }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "consider" => run_consider(request),
        "afterFinishCheck" => run_after_finish_check(request),
        "afterFailure" => run_after_failure(request),
        "claim" => run_claim(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_plan_continuation_v1(
    input: *const c_char,
) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_consider() -> Value {
        json!({
            "op": "consider",
            "chained": false,
            "previousKind": null,
            "previousOpenSteps": null,
            "previousAnswer": null,
            "previousIdleTurns": 0,
            "previousEvidence": [],
            "turnEvidence": [],
            "count": 0,
            "limit": 5,
            "openCount": 0,
            "openSignature": "[]",
            "answer": "Done.",
            "inputWorked": true,
            "mode": "allowed",
            "stoppedBefore": false,
            "nextStepNotFalse": true,
        })
    }

    #[test]
    fn continues_plan_when_open_steps_exist() {
        let mut req = base_consider();
        req["openCount"] = json!(2);
        req["openSignature"] = json!("[\"s1\",\"s2\"]");
        let res = handle(&req).expect("plan continuation");
        assert_eq!(res["outcome"], "continue");
        assert_eq!(res["kind"], "plan");
        assert_eq!(res["shown"]["current"], 1);
        assert_eq!(res["shown"]["limit"], 5);
        assert_eq!(res["shown"]["last"], false);
        assert_eq!(res["idleTurns"], 0);
    }

    #[test]
    fn stops_chained_plan_without_progress() {
        let mut req = base_consider();
        req["chained"] = json!(true);
        req["previousKind"] = json!("plan");
        req["previousOpenSteps"] = json!("[\"s1\"]");
        req["openCount"] = json!(1);
        req["openSignature"] = json!("[\"s1\"]");
        req["inputWorked"] = json!(false);
        let res = handle(&req).expect("stopped plan");
        assert_eq!(res["outcome"], "stopped");
        assert_eq!(res["progressed"], false);
        assert_eq!(res["idleTurns"], 1);
    }

    #[test]
    fn repeats_evidence_clears_worked_on_finish_check() {
        let mut req = base_consider();
        req["chained"] = json!(true);
        req["previousKind"] = json!("finishCheck");
        req["previousEvidence"] = json!(["cmd:1"]);
        req["turnEvidence"] = json!(["cmd:1"]);
        req["inputWorked"] = json!(true);
        let res = handle(&req).expect("check at limit");
        assert_eq!(res["worked"], false);
        assert_eq!(res["outcome"], "check");
        assert_eq!(res["keepMode"], "checkFinal");
    }

    #[test]
    fn after_finish_check_transitions() {
        let cont = handle(&json!({
            "op": "afterFinishCheck",
            "hasChain": true,
            "chainKind": "finishCheck",
            "hasGap": false,
            "isFinal": false,
            "count": 2,
            "limit": 5,
            "idleTurns": 1,
        }))
        .expect("continue");
        assert_eq!(cont["outcome"], "continue");
        assert_eq!(cont["count"], 3);
        assert_eq!(cont["shown"]["current"], 3);
        assert_eq!(cont["shown"]["last"], false);

        let limited = handle(&json!({
            "op": "afterFinishCheck",
            "hasChain": true,
            "chainKind": "finishCheck",
            "hasGap": false,
            "isFinal": true,
            "count": 5,
            "limit": 5,
            "idleTurns": 2,
        }))
        .expect("limitReached");
        assert_eq!(limited["outcome"], "limitReached");

        let none = handle(&json!({
            "op": "afterFinishCheck",
            "hasChain": false,
            "chainKind": null,
            "hasGap": false,
            "isFinal": false,
            "count": 0,
            "limit": 5,
            "idleTurns": 0,
        }))
        .expect("null");
        assert_eq!(none["outcome"], "null");
    }
}
