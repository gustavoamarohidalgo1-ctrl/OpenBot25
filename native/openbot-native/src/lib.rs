use ring::digest::{Context, SHA256};
use std::ffi::CStr;
use std::fs::File;
use std::io::Read;
use std::os::raw::c_char;
use std::panic::{AssertUnwindSafe, catch_unwind};

mod account_usage;
mod acp_agent_check;
mod acp_agent_command;
mod acp_agent_scan;
mod acp_flavor;
mod advertised_json_schema;
mod agent;
mod agent_client;
mod agent_database_supervisor;
mod agent_folders_tool;
mod agent_history_transfer;
mod agent_memory_selection;
mod agent_memory_store;
mod agent_routine_public;
mod agent_service;
mod agent_sql_rules;
mod agent_store;
mod agent_tables_sql;
mod agent_tasks;
mod agent_waits;
mod antigravity_usage;
mod atomic_file;
mod attention_decisions;
mod attention_registry;
mod bounded_conversation_snapshot;
mod browser_card_fill;
mod browser_cdp_input;
mod browser_cdp_snapshot;
mod browser_cdp_values;
mod browser_challenge;
mod browser_consent;
mod browser_control;
mod browser_diagnostics;
mod browser_element_notes;
mod browser_element_picker;
mod browser_helpers;
mod browser_host;
mod browser_identity;
mod browser_location;
mod browser_page_requests;
mod browser_policy;
mod browser_profiles;
mod browser_proxy_parse;
mod browser_recorder;
mod browser_recorder_permission;
mod browser_shortcuts;
mod browser_snapshot;
mod browser_snapshot_delivery;
mod browser_state_shapes;
mod browser_step;
mod browser_tool_input;
mod browser_unsent_text;
mod card_scrub;
mod channel_capture_message;
mod channel_graph;
mod channel_management;
mod channel_replies;
mod channel_request_returns;
mod channel_service;
mod channel_store;
mod claude_stored_sign_in;
mod cli_code_login;
mod cli_shapes;
mod cli_version_compare;
mod client_browser_tools;
mod client_command;
mod codex_api_models;
mod codex_model_source;
mod context_compaction;
mod conversation_decisions;
mod conversation_merge_helpers;
mod conversation_queries;
mod conversation_read_state;
mod conversation_read_store;
mod conversation_runtime;
mod conversation_search_plan;
mod conversation_snapshots;
mod conversation_writer_keys;
mod credit_media;
mod crm;
mod crm_agent_view;
mod crm_proposed_change;
mod custom_acp_agents;
mod custom_endpoints;
mod daemon;
mod dashboard_refresher;
mod dashboard_tools;
mod database_check_worker;
mod database_core_ops;
mod database_rows;
mod database_schema;
mod database_thread_ops;
mod database_usage_helpers;
mod discord_matching;
mod dispatch;
mod dom_quiet;
mod drain_scheduler;
mod encoded_model_id;
mod feedback_withdrawal;
mod finish_check;
mod flat_background;
mod github_frame;
mod github_matching;
mod github_output;
mod grok_client;
mod grok_media;
mod handoff_history;
mod higgsfield_catalog;
mod higgsfield_media;
mod history_format;
mod history_replay_items;
mod home_directories;
mod home_skills;
mod hosted_site_event_log;
mod hosted_site_events;
mod image_generation;
mod image_interrupt;
mod image_size;
mod instruction_updates;
mod instructions_changes;
mod instructions_result;
mod js_text;
mod jsonl;
mod kimi_sign_in_check;
mod kimi_usage;
mod library;
mod local_mcp_bridge;
mod mailbox_helpers;
mod mailbox_store;
mod mailbox_sync;
mod mcp_media;
mod mcp_oauth_provider;
mod mcp_oauth_proxy;
mod mcp_probe;
mod mcp_redaction;
mod mcp_schema_loops;
mod mcp_server_store;
mod mcp_shapes;
mod mcp_shapes_helpers;
mod mcp_sign_in_page;
mod mcp_tools;
mod memory_hold;
mod memory_review_cursors;
mod memory_review_plan;
mod memory_sites;
mod memory_store;
mod message_pins;
mod message_run_ids;
mod messages;
mod messaging_chunks;
mod messaging_helpers;
mod messaging_store;
mod messaging_tools;
mod model_choice;
mod model_text_limit;
mod model_tools;
mod opencode_config;
mod pi_custom_endpoints;
mod pi_endpoints;
mod pi_key_providers;
mod pi_messages;
mod pi_refusal;
mod pi_windows_shell;
mod plan_continuation;
mod plan_updates;
mod profile_tools;
mod prompt_questions_problem;
mod prompts;
mod protocol;
mod provider_and_order_store;
mod provider_diagnostics;
mod provider_drivers;
mod provider_env_helpers;
mod provider_history_page;
mod provider_models;
mod provider_runtime;
mod providers;
mod queries;
mod quiet_predicates;
mod reply_mask;
mod routine_check_script;
mod routine_flow_graph;
mod routine_quiet;
mod routine_result_store;
mod routine_store;
mod routine_tools;
mod runtime_snapshot;
mod seatbelt_profile;
mod session_settings;
mod setting_links;
mod side_question;
mod skill_frontmatter;
mod skill_learning;
mod skill_loads;
mod skill_scan;
mod skill_suggestion;
mod slack_matching;
mod small_checks;
mod stderr_diagnostics;
mod structured_output;
mod subagent_updates;
mod sunra_catalog;
mod sunra_media;
mod team_chat_store;
mod telegram_matching;
mod thread_and_flow_store;
mod thread_event_compaction;
mod thread_lifecycle;
mod thread_lifecycle_params;
mod thread_message_fold;
mod thread_replay;
mod tls_certificate_errors;
mod tool_call_idempotency;
mod tool_result_text;
mod turn_context;
mod turn_lifecycle;
mod turn_lifecycle_state;
mod turn_slots;
mod unknown_agent;
mod usage_collection;
mod usage_pricing;
mod usage_report_helpers;
mod user_browsing_log;
mod utf16_text;
mod visual_page_text;
mod webhook_routine;
mod webhook_trigger;
mod workflow;
mod workflow_actions;
mod workflow_answers;
mod workflow_file_owners;
mod workflow_github_store;
mod workflow_layout;
mod workflow_run_store;
mod workflow_store;
mod workflow_walk_text;
mod workspace_instructions;
mod workspace_paths;
mod workspace_sandbox;

const ABI_VERSION: u32 = 1;
const OK: i32 = 0;
const INVALID_ARGUMENT: i32 = 1;
const IO_FAILURE: i32 = 2;
const PANIC: i32 = 3;
const OUTPUT_TOO_SMALL: i32 = 4;
const HEX_DIGEST_BYTES: usize = 64;
const HEX_DIGEST_WITH_NUL: usize = HEX_DIGEST_BYTES + 1;
const READ_BUFFER_BYTES: usize = 1024 * 1024;
const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

#[unsafe(no_mangle)]
pub extern "C" fn openbot_native_abi_version() -> u32 {
    ABI_VERSION
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_native_sha256_file(
    path: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> i32 {
    if path.is_null() || out.is_null() {
        return INVALID_ARGUMENT;
    }
    if out_len < HEX_DIGEST_WITH_NUL {
        return OUTPUT_TOO_SMALL;
    }
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let path = unsafe { CStr::from_ptr(path) }
            .to_str()
            .map_err(|_| INVALID_ARGUMENT)?;
        let mut file = File::open(path).map_err(|_| IO_FAILURE)?;
        let mut context = Context::new(&SHA256);
        let mut buffer = vec![0u8; READ_BUFFER_BYTES];
        loop {
            let read = file.read(&mut buffer).map_err(|_| IO_FAILURE)?;
            if read == 0 {
                break;
            }
            context.update(&buffer[..read]);
        }
        let digest = context.finish();
        for (index, byte) in digest.as_ref().iter().enumerate() {
            unsafe {
                *out.add(index * 2) = HEX_DIGITS[(byte >> 4) as usize] as c_char;
                *out.add(index * 2 + 1) = HEX_DIGITS[(byte & 0x0f) as usize] as c_char;
            }
        }
        unsafe { *out.add(HEX_DIGEST_BYTES) = 0 };
        Ok::<(), i32>(())
    }));
    match outcome {
        Ok(Ok(())) => OK,
        Ok(Err(code)) => code,
        Err(_) => PANIC,
    }
}
