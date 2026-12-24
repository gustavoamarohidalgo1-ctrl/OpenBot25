use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn run_surface_dynamic_prompt(request: &Value) -> Option<Value> {
    let has_thread_id = request.get("hasThreadId")?.as_bool()?;
    let has_turn_id = request.get("hasTurnId")?.as_bool()?;
    let has_agent_id = request.get("hasAgentId")?.as_bool()?;
    let has_public_thread_id = request.get("hasPublicThreadId")?.as_bool()?;
    let problem = request.get("problem").and_then(Value::as_str);
    let messaging_thread = request.get("messagingThread")?.as_bool()?;
    let messaging_request_turn = request.get("messagingRequestTurn")?.as_bool()?;

    if let Some(problem_text) = problem {
        return Some(json!({ "code": "invalidProblem", "problem": problem_text }));
    }
    if !has_thread_id || !has_turn_id || !has_agent_id || !has_public_thread_id {
        return Some(json!({ "code": "invalidPlain" }));
    }
    if messaging_thread {
        return Some(json!({ "code": "messagingThread" }));
    }
    if messaging_request_turn {
        return Some(json!({ "code": "messagingRequestTurn" }));
    }
    Some(json!({ "code": "proceed" }))
}

fn run_surface_prompt(request: &Value) -> Option<Value> {
    let has_thread_id = request.get("hasThreadId")?.as_bool()?;
    let has_turn_id = request.get("hasTurnId")?.as_bool()?;
    let has_agent_id = request.get("hasAgentId")?.as_bool()?;
    let questions_valid = request.get("questionsValid")?.as_bool()?;
    let messaging_thread = request.get("messagingThread")?.as_bool()?;
    let messaging_request_turn = request.get("messagingRequestTurn")?.as_bool()?;

    if !has_thread_id
        || !has_turn_id
        || !has_agent_id
        || !questions_valid
        || messaging_thread
        || messaging_request_turn
    {
        return Some(json!({ "decision": "empty" }));
    }
    Some(json!({ "decision": "proceed" }))
}

fn run_auto_approve(request: &Value) -> Option<Value> {
    let workspace_sandboxed = request.get("workspaceSandboxed")?.as_bool()?;
    let policy_allows = request.get("policyAllows")?.as_bool()?;
    Some(json!({ "allowed": !workspace_sandboxed && policy_allows }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "surfaceDynamicPrompt" => run_surface_dynamic_prompt(request),
        "surfacePrompt" => run_surface_prompt(request),
        "autoApprove" => run_auto_approve(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_attention_decisions_v1(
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

    #[test]
    fn surface_dynamic_prompt_returns_proceed_on_valid_request() {
        let res = handle(&json!({
            "op": "surfaceDynamicPrompt",
            "hasThreadId": true,
            "hasTurnId": true,
            "hasAgentId": true,
            "hasPublicThreadId": true,
            "problem": null,
            "messagingThread": false,
            "messagingRequestTurn": false
        }))
        .unwrap();
        assert_eq!(res["code"], "proceed");
    }

    #[test]
    fn surface_dynamic_prompt_rejects_messaging_and_problems() {
        let prob = handle(&json!({
            "op": "surfaceDynamicPrompt",
            "hasThreadId": true,
            "hasTurnId": true,
            "hasAgentId": true,
            "hasPublicThreadId": true,
            "problem": "missing options",
            "messagingThread": false,
            "messagingRequestTurn": false
        }))
        .unwrap();
        assert_eq!(prob["code"], "invalidProblem");
        assert_eq!(prob["problem"], "missing options");

        let msg = handle(&json!({
            "op": "surfaceDynamicPrompt",
            "hasThreadId": true,
            "hasTurnId": true,
            "hasAgentId": true,
            "hasPublicThreadId": true,
            "problem": null,
            "messagingThread": true,
            "messagingRequestTurn": false
        }))
        .unwrap();
        assert_eq!(msg["code"], "messagingThread");
    }

    #[test]
    fn auto_approve_blocks_when_workspace_sandboxed() {
        assert_eq!(
            handle(&json!({
                "op": "autoApprove",
                "workspaceSandboxed": true,
                "policyAllows": true
            }))
            .unwrap()["allowed"],
            false
        );
        assert_eq!(
            handle(&json!({
                "op": "autoApprove",
                "workspaceSandboxed": false,
                "policyAllows": true
            }))
            .unwrap()["allowed"],
            true
        );
    }
}
