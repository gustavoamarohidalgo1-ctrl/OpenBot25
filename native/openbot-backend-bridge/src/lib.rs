#![recursion_limit = "512"]

mod acp_misc_logic;
mod agent_memory_planning;
mod agent_memory_store_state;
mod agent_prompt_logic;
mod agent_service;
mod agent_service_logic;
mod agent_store_logic;
mod agent_tasks;
mod agent_tool_rules;
mod agent_tools_logic;
mod attention_flow;
mod backend_logic;
mod backend_medium_logic;
mod boot_recovery;
mod browser_cdp_flow;
mod browser_control_sessions;
mod browser_host_logic;
mod browser_host_state;
mod browser_logic;
mod browser_recorder_state;
mod browser_rules;
mod browser_uploads_state;
mod card_scrub_state;
mod channel_flow;
mod channel_logic;
mod channel_service_state;
mod channel_store_state;
mod claude_history_flow;
mod cli_flow;
mod client_pure_logic;
mod client_rules;
mod codex_api_models;
mod connection_rules;
mod context_compaction;
mod conversation_flow;
mod conversation_queries_state;
mod conversation_writer_state;
mod coordination_rules;
mod credit_media_state;
mod crm_source_sync;
mod crm_workflow_rules;
mod crm_write;
mod custom_endpoints_state;
mod database_logic;
mod delta_buffer;
mod drain_scheduler_state;
mod duplication_gate;
mod history_rules;
mod hosted_site_state;
mod instructions_changes;
mod js_text;
mod live_voice_state;
mod local_mcp_bridge;
mod mailbox_delivery_gate;
mod mailbox_logic;
mod mailbox_store_state;
mod mailbox_sync_state;
mod mcp_flow;
mod mcp_handoff_log;
mod mcp_oauth_flow;
mod media_catalog;
mod memory_flow;
mod memory_hold;
mod memory_review_cursors;
mod messaging_driver_logic;
mod messaging_flow;
mod messaging_oauth_logic;
mod messaging_rules;
mod messaging_threads_flow;
mod model_catalog;
mod orchestration_flow;
mod pending_agent_sets;
mod pending_server_requests;
mod plan_continuation;
mod plan_updates;
mod provider_accounts;
mod provider_cli_logic;
mod provider_diagnostics;
mod provider_rules;
mod provider_runtime;
mod provider_runtime_logic;
mod provider_runtime_state;
mod provider_sign_in_waits;
mod queue_controls_state;
mod routine_scheduler;
mod scheduler_voice_logic;
mod service_rules;
mod storage_usage_state;
mod store_rules;
mod thread_items;
mod thread_lifecycle;
mod tool_discovery_state;
mod tool_router_flow;
mod tool_router_logic;
mod tool_router_state;
mod turn_context;
mod turn_lifecycle_flow;
mod turn_lifecycle_state;
mod turn_logic;
mod turn_messaging_logic;
mod turn_rules;
mod usage_limit_gate;
mod user_browsing_log;
mod whatsapp_agent_driver_state;
mod whatsapp_chats_state;
mod whatsapp_session_state;
mod workflows_flow;
mod workflows_logic;

use serde_json::Value;
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    if op.starts_with("planContinuation.") {
        plan_continuation::run(request)
    } else if op.starts_with("providerAccounts.") {
        provider_accounts::run(request)
    } else if op.starts_with("providerRuntime.") {
        provider_runtime::run(request)
    } else if op.starts_with("profileSave.") || op.starts_with("sessionSettings.") {
        pending_agent_sets::run(request)
    } else if op.starts_with("pendingServerRequests.") {
        pending_server_requests::run(request)
    } else if op.starts_with("providerSignInWaits.") {
        provider_sign_in_waits::run(request)
    } else if op.starts_with("planUpdates.") {
        plan_updates::run(request)
    } else if op.starts_with("turnContext.") {
        turn_context::run(request)
    } else if op.starts_with("providerDiagnostics.") {
        provider_diagnostics::run(request)
    } else if op.starts_with("instructionsChanges.") {
        instructions_changes::run(request)
    } else if op.starts_with("memoryReviewCursors.") {
        memory_review_cursors::run(request)
    } else if op.starts_with("mailboxDeliveryGate.") {
        mailbox_delivery_gate::run(request)
    } else if op.starts_with("duplicationGate.") {
        duplication_gate::run(request)
    } else if op.starts_with("mcpHandoffLog.") {
        mcp_handoff_log::run(request)
    } else if op.starts_with("agentTasks.") {
        agent_tasks::run(request)
    } else if op.starts_with("agentMemoryPlanning.") {
        agent_memory_planning::run(request)
    } else if op.starts_with("agentService.") {
        agent_service::run(request)
    } else if op.starts_with("deltaBuffer.") {
        delta_buffer::run(request)
    } else if op.starts_with("threadLifecycle.") {
        thread_lifecycle::run(request)
    } else if op.starts_with("routineScheduler.") {
        routine_scheduler::run(request)
    } else if op.starts_with("localMcpBridge.") {
        local_mcp_bridge::run(request)
    } else if op.starts_with("modelCatalog.") {
        model_catalog::run(request)
    } else if op.starts_with("mediaCatalog.") {
        media_catalog::run(request)
    } else if op.starts_with("memoryHold.") {
        memory_hold::run(request)
    } else if op.starts_with("codexApiModels.") {
        codex_api_models::run(request)
    } else if op.starts_with("browserControlSessions.") {
        browser_control_sessions::run(request)
    } else if op.starts_with("crmWrite.") {
        crm_write::run(request)
    } else if op.starts_with("crmSourceSync.") {
        crm_source_sync::run(request)
    } else if op.starts_with("bootRecovery.") {
        boot_recovery::run(request)
    } else if op.starts_with("contextCompaction.") {
        context_compaction::run(request)
    } else if op.starts_with("creditMediaState.") {
        credit_media_state::run(request)
    } else if op.starts_with("userBrowsingLog.") {
        user_browsing_log::run(request)
    } else if op.starts_with("usageLimitGate.") {
        usage_limit_gate::run(request)
    } else if op.starts_with("threadItems.") {
        thread_items::run(request)
    } else if op.starts_with("messagingThreadsFlow.") {
        messaging_threads_flow::run(request)
    } else if op.starts_with("memoryFlow.") {
        memory_flow::run(request)
    } else if op.starts_with("turnLifecycleFlow.") {
        turn_lifecycle_flow::run(request)
    } else if op.starts_with("channelFlow.") {
        channel_flow::run(request)
    } else if op.starts_with("conversationFlow.") {
        conversation_flow::run(request)
    } else if op.starts_with("claudeHistoryFlow.") {
        claude_history_flow::run(request)
    } else if op.starts_with("acpConfigurationFlow.") {
        openbot_acp_logic::acp_configuration_flow::run(request)
    } else if op.starts_with("cliFlow.") {
        cli_flow::run(request)
    } else if op.starts_with("orchestrationFlow.") {
        orchestration_flow::run(request)
    } else if op.starts_with("browserCdpFlow.") {
        browser_cdp_flow::run(request)
    } else if op.starts_with("attentionFlow.") {
        attention_flow::run(request)
    } else if op.starts_with("mcpFlow.") {
        mcp_flow::run(request)
    } else if op.starts_with("messagingFlow.") {
        messaging_flow::run(request)
    } else if op.starts_with("toolRouterFlow.") {
        tool_router_flow::run(request)
    } else if op.starts_with("mcpOAuthFlow.") {
        mcp_oauth_flow::run(request)
    } else if op.starts_with("workflowsFlow.") {
        workflows_flow::run(request)
    } else if op.starts_with("messagingDriverLogic.") {
        messaging_driver_logic::run(request)
    } else if op.starts_with("providerRuntimeLogic.") {
        provider_runtime_logic::run(request)
    } else if op.starts_with("channelLogic.") {
        channel_logic::run(request)
    } else if op.starts_with("databaseLogic.") {
        database_logic::run(request)
    } else if op.starts_with("backendMediumLogic.") {
        backend_medium_logic::run(request)
    } else if op.starts_with("mailboxLogic.") {
        mailbox_logic::run(request)
    } else if op.starts_with("acpMiscLogic.") {
        acp_misc_logic::run(request)
    } else if op.starts_with("schedulerVoiceLogic.") {
        scheduler_voice_logic::run(request)
    } else if op.starts_with("agentToolsLogic.") {
        agent_tools_logic::run(request)
    } else if op.starts_with("agentStoreLogic.") {
        agent_store_logic::run(request)
    } else if op.starts_with("agentPromptLogic.") {
        agent_prompt_logic::run(request)
    } else if op.starts_with("agentToolRules.") {
        agent_tool_rules::run(request)
    } else if op.starts_with("connectionRules.") {
        connection_rules::run(request)
    } else if op.starts_with("crmWorkflowRules.") {
        crm_workflow_rules::run(request)
    } else if op.starts_with("historyRules.") {
        history_rules::run(request)
    } else if op.starts_with("messagingRules.") {
        messaging_rules::run(request)
    } else if op.starts_with("providerRules.") {
        provider_rules::run(request)
    } else if op.starts_with("browserRules.") {
        browser_rules::run(request)
    } else if op.starts_with("clientRules.") {
        client_rules::run(request)
    } else if op.starts_with("coordinationRules.") {
        coordination_rules::run(request)
    } else if op.starts_with("serviceRules.") {
        service_rules::run(request)
    } else if op.starts_with("storeRules.") {
        store_rules::run(request)
    } else if op.starts_with("turnRules.") {
        turn_rules::run(request)
    } else if op.starts_with("agentServiceLogic.") {
        agent_service_logic::run(request)
    } else if op.starts_with("browserLogic.") {
        browser_logic::run(request)
    } else if op.starts_with("browserHostLogic.") {
        browser_host_logic::run(request)
    } else if op.starts_with("clientPureLogic.") {
        client_pure_logic::run(request)
    } else if op.starts_with("messagingOauthLogic.") {
        messaging_oauth_logic::run(request)
    } else if op.starts_with("providerCliLogic.") {
        provider_cli_logic::run(request)
    } else if op.starts_with("turnMessagingLogic.") {
        turn_messaging_logic::run(request)
    } else if op.starts_with("turnLogic.") {
        turn_logic::run(request)
    } else if op.starts_with("toolRouterLogic.") {
        tool_router_logic::run(request)
    } else if op.starts_with("workflowsLogic.") {
        workflows_logic::run(request)
    } else if op.starts_with("backendLogic.") {
        backend_logic::run(request)
    } else if op.starts_with("hostedSiteState.") {
        hosted_site_state::run(request)
    } else if op.starts_with("liveVoiceState.") {
        live_voice_state::run(request)
    } else if op.starts_with("queueControlsState.") {
        queue_controls_state::run(request)
    } else if op.starts_with("customEndpointsState.") {
        custom_endpoints_state::run(request)
    } else if op.starts_with("toolDiscoveryState.") {
        tool_discovery_state::run(request)
    } else if op.starts_with("browserUploadsState.") {
        browser_uploads_state::run(request)
    } else if op.starts_with("mailboxSyncState.") {
        mailbox_sync_state::run(request)
    } else if op.starts_with("drainSchedulerState.") {
        drain_scheduler_state::run(request)
    } else if op.starts_with("channelStoreState.") {
        channel_store_state::run(request)
    } else if op.starts_with("mailboxStoreState.") {
        mailbox_store_state::run(request)
    } else if op.starts_with("browserHostState.") {
        browser_host_state::run(request)
    } else if op.starts_with("whatsappSessionState.") {
        whatsapp_session_state::run(request)
    } else if op.starts_with("conversationQueriesState.") {
        conversation_queries_state::run(request)
    } else if op.starts_with("browserRecorderState.") {
        browser_recorder_state::run(request)
    } else if op.starts_with("storageUsageState.") {
        storage_usage_state::run(request)
    } else if op.starts_with("agentMemoryStoreState.") {
        agent_memory_store_state::run(request)
    } else if op.starts_with("whatsappChatsState.") {
        whatsapp_chats_state::run(request)
    } else if op.starts_with("whatsappAgentDriverState.") {
        whatsapp_agent_driver_state::run(request)
    } else if op.starts_with("conversationWriterState.") {
        conversation_writer_state::run(request)
    } else if op.starts_with("cardScrubState.") {
        card_scrub_state::run(request)
    } else if op.starts_with("toolRouterState.") {
        tool_router_state::run(request)
    } else if op.starts_with("turnLifecycleState.") {
        turn_lifecycle_state::run(request)
    } else if op.starts_with("channelServiceState.") {
        channel_service_state::run(request)
    } else if op.starts_with("providerRuntimeState.") {
        provider_runtime_state::run(request)
    } else {
        Err("invalidRequest".to_string())
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_backend_bridge_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_backend_bridge_text(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return ptr::null_mut();
    }
    let answer = catch_unwind(|| {
        let input = unsafe { CStr::from_ptr(request) }.to_bytes();
        serde_json::from_slice(input)
            .map_err(|_| "invalidRequest".to_string())
            .and_then(run)
    })
    .unwrap_or_else(|_| Err("internal".to_string()));
    let text = match answer {
        Ok(result) => format!("{{\"ok\":true,\"result\":{result}}}"),
        Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
    };
    CString::new(text).map_or(ptr::null_mut(), CString::into_raw)
}
