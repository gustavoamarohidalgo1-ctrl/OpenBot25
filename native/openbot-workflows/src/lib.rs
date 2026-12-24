mod format;
mod lifecycle;
mod state;
mod support;
mod triggers;

use serde_json::Value;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn run(request: Value) -> Result<Value, String> {
    let object = support::object(&request)?;
    let op = support::text(object, "op")?;
    match op {
        "createState" => state::create(),
        "dropState" => state::drop_instance(&request),
        "queueShown" => state::queue_shown(&request),
        "queueSettle" => state::queue_settle(&request),
        "queueDelivery" => state::queue_delivery(&request),
        "queueIds" => state::queue_ids(&request),
        "paidAdd" => state::paid_add(&request),
        "paidDelete" => state::paid_delete(&request),
        "paidHas" => state::paid_has(&request),
        "idempotencyKey" => format::idempotency_key(&request),
        "agentTaskText" => format::agent_task_text(&request),
        "modelPromptWithAsk" => format::model_prompt_with_ask(&request),
        "answerRetryPrompt" => format::answer_retry_prompt(&request),
        "generationOutcomePlan" => format::generation_outcome_plan(&request),
        "generationAnswerStage" => format::generation_answer_stage(&request),
        "generationFinalPlan" => format::generation_final_plan(&request),
        "conditionOutcome" => format::condition_outcome(&request),
        "outputErrorKey" => format::output_error_key(&request),
        "mediaEmpty" => format::media_empty(&request),
        "mediaRequestPlan" => format::media_request_plan(&request),
        "mediaPathsSupported" => format::media_paths_supported(&request),
        "resumesPaidMedia" => format::resumes_paid_media(&request),
        "answerGapKey" => format::answer_gap_key(&request),
        "deliveryPlan" => lifecycle::delivery_plan(&request),
        "answerResolvePlan" => lifecycle::answer_resolve_plan(&request),
        "answerFixPlan" => lifecycle::answer_fix_plan(&request),
        "sendOutputPlan" => lifecycle::send_output_plan(&request),
        "channelNotePlan" => lifecycle::channel_note_plan(&request),
        "channelPostOutcome" => lifecycle::channel_post_outcome(&request),
        "resumeOutputPlan" => lifecycle::resume_output_plan(&request),
        "sendChatPlan" => lifecycle::send_chat_plan(&request),
        "postResultPlan" => lifecycle::post_result_plan(&request),
        "executePlan" => lifecycle::execute_plan(&request),
        "triggerOutputPlan" => lifecycle::trigger_output_plan(&request),
        "agentRunContext" => lifecycle::agent_run_context(&request),
        "githubActionKey" => lifecycle::github_action_key(&request),
        "githubSendDecision" => lifecycle::github_send_decision(&request),
        "runEndPlan" => lifecycle::run_end_plan(&request),
        "stopNowSkip" => lifecycle::stop_now_skip(&request),
        "sweepStepPlan" => lifecycle::sweep_step_plan(&request),
        "startRunPlan" => lifecycle::start_run_plan(&request),
        "beginStartPlan" => lifecycle::begin_start_plan(&request),
        "beginScopeCheck" => lifecycle::begin_scope_check(&request),
        "reusedStepPlans" => lifecycle::reused_step_plans(&request),
        "retryStepPlan" => lifecycle::retry_step_plan(&request),
        "latestStepSelection" => lifecycle::latest_step_selection(&request),
        "decidePlan" => lifecycle::decide_plan(&request),
        "stepCreateMeta" => lifecycle::step_create_meta(&request),
        "startStepInputPlan" => lifecycle::start_step_input_plan(&request),
        "stepExecutePlan" => lifecycle::step_execute_plan(&request),
        "toolAnswerPrecheck" => lifecycle::tool_answer_precheck(&request),
        "toolAnswerAfterRead" => lifecycle::tool_answer_after_read(&request),
        "workflowScope" => lifecycle::workflow_scope(&request),
        "webhookPrecheck" => triggers::webhook_precheck(&request),
        "webhookPausedPlan" => triggers::webhook_paused_plan(&request),
        "webhookAnswerPlan" => triggers::webhook_answer_plan(&request),
        "webhookGate" => triggers::webhook_gate(&request),
        "webhookStartPlan" => triggers::webhook_start_plan(&request),
        "startScheduledPrecheck" => triggers::start_scheduled_precheck(&request),
        "mentionTriggerSelection" => triggers::mention_trigger_selection(&request),
        "mentionOpenPlan" => triggers::mention_open_plan(&request),
        "mentionResult" => triggers::mention_result(&request),
        "githubTriggerSelection" => triggers::github_trigger_selection(&request),
        "githubWatchedRepositories" => triggers::github_watched_repositories(&request),
        "githubChainTooLong" => triggers::github_chain_too_long(&request),
        "githubStartWaitingPolicy" => triggers::github_start_waiting_policy(&request),
        "githubReceivePolicy" => triggers::github_receive_policy(&request),
        "githubOfflinePlan" => triggers::github_offline_plan(&request),
        "githubLastEventEligibility" => triggers::github_last_event_eligibility(&request),
        "githubRepositoryMatches" => triggers::github_repository_matches(&request),
        "githubFirstMatchingFact" => triggers::github_first_matching_fact(&request),
        "githubChoiceMerge" => triggers::github_choice_merge(&request),
        "githubStartFailure" => triggers::github_start_failure(&request),
        _ => Err(support::invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workflows_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workflows_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| support::invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| support::invalid())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({"ok": true, "result": {"value": result}}).to_string()),
            Err(code) => Ok(serde_json::json!({"ok": false, "code": code}).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({"ok": false, "code": code}).to_string(),
        Err(_) => serde_json::json!({"ok": false, "code": "internal"}).to_string(),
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
