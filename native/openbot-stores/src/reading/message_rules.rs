use crate::js_text::{js_trim, utf16_len};
use crate::reading::json::{Json, Record, bounded, is_flag, is_string, is_true, list, nullable, number, one_of, record};

const INPUT_IDENTIFIER_LIMIT: usize = 128;
const ACCOUNT_NAME_LIMIT: usize = 120;
pub const ROUTINE_NAME_LIMIT: usize = 80;
const AGENT_MEMORY_TEXT_LIMIT: usize = 500;
const AGENT_INSTRUCTIONS_FILE_LIMIT: usize = 32_000;
const MESSAGE_TEXT_LIMIT: usize = 100_000;
const PROMPT_QUESTIONS_LIMIT: usize = 32;
const PROMPT_OPTIONS_LIMIT: usize = 5;
const PROMPT_HEADER_LIMIT: usize = 120;
const PROMPT_QUESTION_LIMIT: usize = 2_000;
const PROMPT_OPTION_LABEL_LIMIT: usize = 120;
const PROMPT_OPTION_DESCRIPTION_LIMIT: usize = 2_000;
const ATTACHMENTS_LIMIT: usize = 10;
const MESSAGE_RECIPIENTS_LIMIT: usize = 32;
const TEAM_MEMBERS_LIMIT: usize = 100;
const AVATAR_URL_LIMIT: usize = 2_048;
const ATTACHMENT_NAME_LIMIT: usize = 255;
const MIME_TYPE_LIMIT: usize = 255;
const PLAN_STEPS_LIMIT: usize = 100;
const TRACE_STEP_LIMIT: usize = 500;
const TRACE_TEXT_LIMIT: usize = 500;
const TIME_LIMIT: usize = 160;
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
const DELIVERY_STATUSES: [&str; 7] =
    ["queued", "starting", "running", "completed", "failed", "interrupted", "cancelled"];
const SUBAGENT_STEP_KINDS: [&str; 8] = ["thinking", "text", "search", "read", "edit", "command", "web", "tool"];
const BLOCK_TYPES: [&str; 4] = ["confirm", "quick_replies", "choice", "form"];
const BLOCK_STATUSES: [&str; 4] = ["pending", "answered", "expired", "closed"];
const REQUIRED_FIELDS: [&str; 5] = ["id", "text", "createdAt", "author", "status"];

fn is_identifier(value: Json<'_>) -> bool {
    value.get() != "\"\"" && bounded(INPUT_IDENTIFIER_LIMIT)(value)
}

fn is_full_text(value: Json<'_>) -> bool {
    value.text().is_some_and(|text| !text.is_empty())
}

fn is_count(value: Json<'_>) -> bool {
    number(|count| count.fract() == 0.0 && (0.0..=MAX_SAFE_INTEGER).contains(&count))(value)
}

fn is_image_side(value: Json<'_>) -> bool {
    number(|side| side.fract() == 0.0 && side > 0.0 && side <= 100_000.0)(value)
}

fn is_position(value: Json<'_>) -> bool {
    nullable(number(|position| position.fract() == 0.0 && position >= 1.0))(value)
}

fn is_thumbhash(value: Json<'_>) -> bool {
    value.text().is_some_and(|text| {
        let bare = text.strip_suffix("==").or_else(|| text.strip_suffix('=')).unwrap_or(&text);
        (6..=64).contains(&bare.len())
            && bare.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'))
    })
}

pub fn is_attachment(value: Json<'_>) -> bool {
    record(|file| {
        file.has("id", is_identifier)
            && file.has("name", bounded(ATTACHMENT_NAME_LIMIT))
            && file.has("size", number(|size| size >= 0.0))
            && file.has("kind", one_of(&["image", "file"]))
            && file.has("mimeType", bounded(MIME_TYPE_LIMIT))
            && file.has("previewKind", one_of(&["image", "pdf", "text", "none"]))
            && file.has("previewUrl", nullable(bounded(AVATAR_URL_LIMIT)))
            && file.may_have("width", is_image_side)
            && file.may_have("height", is_image_side)
            && file.may_have("thumbhash", is_thumbhash)
    })(value)
}

fn is_sender(sender: &Record<'_>) -> bool {
    sender.has("id", is_identifier) && sender.has("name", bounded(ACCOUNT_NAME_LIMIT))
}

fn is_reaction(reaction: &Record<'_>) -> bool {
    reaction.has("emoji", is_full_text)
        && reaction.has(
            "actor",
            record(|actor| match actor.text("kind").as_deref() {
                Some("user") => true,
                Some("agent") => actor.has("agentId", is_full_text),
                _ => false,
            }),
        )
}

fn is_delivery(delivery: &Record<'_>) -> bool {
    delivery.has("id", is_identifier)
        && delivery.has("status", one_of(&DELIVERY_STATUSES))
        && delivery.has("position", is_position)
}

fn is_exchange_delivery(delivery: &Record<'_>) -> bool {
    is_delivery(delivery)
        && delivery.has("recipientAgentId", is_identifier)
        && delivery.has("error", nullable(bounded(MESSAGE_TEXT_LIMIT)))
}

fn is_exchange(exchange: &Record<'_>) -> bool {
    exchange.has("direction", one_of(&["incoming", "outgoing"]))
        && exchange.has("messageId", is_identifier)
        && exchange.has("senderAgentId", is_identifier)
        && exchange.has("recipientAgentIds", list(MESSAGE_RECIPIENTS_LIMIT, is_identifier))
        && exchange.has("replyToMessageId", nullable(is_identifier))
        && exchange.has("deliveries", list(MESSAGE_RECIPIENTS_LIMIT, record(is_exchange_delivery)))
        && exchange.may_have("expectsReply", is_flag)
        && exchange.may_have("senderTaskId", is_identifier)
}

fn is_option(option: &Record<'_>) -> bool {
    option.has("label", bounded(PROMPT_OPTION_LABEL_LIMIT))
        && option.has("description", bounded(PROMPT_OPTION_DESCRIPTION_LIMIT))
}

fn is_question(question: &Record<'_>) -> bool {
    question.has("id", bounded(INPUT_IDENTIFIER_LIMIT))
        && question.has("header", bounded(PROMPT_HEADER_LIMIT))
        && question.has("question", bounded(PROMPT_QUESTION_LIMIT))
        && question.may_have("detail", bounded(PROMPT_QUESTION_LIMIT))
        && question.has("isSecret", is_flag)
        && question.may_have("multiSelect", is_flag)
        && question.has("options", nullable(list(PROMPT_OPTIONS_LIMIT, record(is_option))))
}

fn is_response(response: &Record<'_>) -> bool {
    match response.text("status").as_deref() {
        Some("skipped") => true,
        Some("answered") => response.may_have("answers", list(usize::MAX, is_string)),
        _ => false,
    }
}

fn is_resolution(resolution: &Record<'_>) -> bool {
    match resolution.text("status").as_deref() {
        Some("cancelled" | "expired") => true,
        Some("answered") => resolution
            .has("responses", record(|responses| responses.fields().all(|(_, response)| record(is_response)(response)))),
        _ => false,
    }
}

fn is_question_prompt(prompt: &Record<'_>) -> bool {
    prompt.has("requestId", |id| id.number().is_some() || is_identifier(id))
        && prompt.has("questions", list(PROMPT_QUESTIONS_LIMIT, record(is_question)))
        && prompt.has("resolution", nullable(record(is_resolution)))
}

fn is_plan_step(step: &Record<'_>) -> bool {
    step.has("id", is_identifier)
        && step.has("text", bounded(PROMPT_QUESTION_LIMIT))
        && step.may_have("activeText", bounded(PROMPT_QUESTION_LIMIT))
        && step.has("status", one_of(&["pending", "inProgress", "completed"]))
}

fn is_plan(plan: &Record<'_>) -> bool {
    plan.has("explanation", nullable(bounded(PROMPT_QUESTION_LIMIT)))
        && plan.has("steps", list(PLAN_STEPS_LIMIT, record(is_plan_step)))
}

fn is_subagent_step(step: &Record<'_>) -> bool {
    step.has("id", is_identifier) && step.has("kind", one_of(&SUBAGENT_STEP_KINDS)) && step.has("text", bounded(500))
}

fn is_subagent(agent: &Record<'_>) -> bool {
    agent.has("id", is_identifier)
        && agent.has("title", bounded(300))
        && agent.has("agentType", nullable(bounded(80)))
        && agent.has("prompt", nullable(bounded(2_000)))
        && agent.has("status", one_of(&["running", "completed", "failed", "stopped"]))
        && agent.has("startedAt", bounded(TIME_LIMIT))
        && agent.has("endedAt", nullable(bounded(TIME_LIMIT)))
        && agent.has("steps", list(40, record(is_subagent_step)))
        && agent.has("error", nullable(bounded(500)))
        && agent.may_have("background", is_true)
}

fn is_memory_change(change: &Record<'_>) -> bool {
    change.has("memoryId", is_identifier)
        && change.has("action", one_of(&["saved", "updated", "forgotten", "notChanged"]))
        && change.has("text", bounded(AGENT_MEMORY_TEXT_LIMIT))
        && change.may_have("previousText", bounded(AGENT_MEMORY_TEXT_LIMIT))
}

fn is_instructions_change(change: &Record<'_>) -> bool {
    change.has("before", bounded(AGENT_INSTRUCTIONS_FILE_LIMIT))
        && change.has("after", bounded(AGENT_INSTRUCTIONS_FILE_LIMIT))
}

fn is_skill_suggestion(suggestion: &Record<'_>) -> bool {
    suggestion.text("name").is_some_and(|name| utf16_len(&name) <= 200 && !js_trim(&name).is_empty())
}

fn is_domain_label(label: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    !label.is_empty()
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label.bytes().all(|byte| is_plain(byte) || byte == b'-')
}

fn is_domain(value: Json<'_>) -> bool {
    value.text().is_some_and(|text| {
        text.len() <= 253
            && text.rsplit_once('.').is_some_and(|(labels, suffix)| {
                (2..=63).contains(&suffix.len())
                    && suffix.bytes().all(|byte| byte.is_ascii_lowercase())
                    && labels.split('.').all(is_domain_label)
            })
    })
}

fn is_transaction_hash(value: Json<'_>) -> bool {
    value.text().is_some_and(|text| {
        (32..=64).contains(&text.len())
            && text.bytes().all(|byte| byte.is_ascii_alphanumeric() && !matches!(byte, b'0' | b'I' | b'O' | b'l'))
    })
}

fn is_payment(payment: &Record<'_>) -> bool {
    payment.has("domain", is_domain)
        && payment.has("amount", bounded(80))
        && payment.has("symbol", bounded(160))
        && payment.has("reason", bounded(500))
        && payment.has("state", one_of(&["sending", "paid", "rejected", "failed", "uncertain"]))
        && payment.has("automatic", is_flag)
        && payment.has("transactionHash", nullable(is_transaction_hash))
        && payment.has("detail", nullable(bounded(1_000)))
}

fn is_trace_step(step: &Record<'_>) -> bool {
    step.has("id", is_identifier)
        && step.has("kind", one_of(&["reasoning", "tool", "message"]))
        && ["text", "command", "error"].iter().all(|name| step.may_have(name, bounded(TRACE_TEXT_LIMIT)))
        && step.may_have("recipientAgentIds", list(MESSAGE_RECIPIENTS_LIMIT, is_identifier))
        && step.has("startedAt", bounded(TIME_LIMIT))
        && step.has("endedAt", nullable(bounded(TIME_LIMIT)))
        && step.may_have("failed", is_true)
}

pub fn is_turn_trace(value: Json<'_>) -> bool {
    record(|trace| {
        trace.has("startedAt", bounded(TIME_LIMIT))
            && trace.has("endedAt", nullable(bounded(TIME_LIMIT)))
            && trace.has("steps", list(TRACE_STEP_LIMIT, record(is_trace_step)))
            && trace.may_have("tokens", is_count)
            && trace.may_have("cachedInput", is_count)
            && trace.may_have("costUsd", nullable(number(|cost| cost.is_finite() && cost >= 0.0)))
    })(value)
}

fn is_block_id(value: Json<'_>) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'-');
    value.text().is_some_and(|id| (1..=64).contains(&id.len()) && !id.starts_with('_') && id.bytes().all(is_plain))
}

fn is_block(block: &Record<'_>) -> bool {
    block.has("version", number(|version| version == 1.0))
        && block.has("blockId", is_block_id)
        && block.has("spec", record(|spec| spec.has("type", one_of(&BLOCK_TYPES))))
        && block.has("state", record(|state| state.has("status", one_of(&BLOCK_STATUSES))))
}

fn is_routine(routine: &Record<'_>) -> bool {
    routine.has("routineId", is_identifier)
        && routine.has("runId", is_identifier)
        && routine.has("name", bounded(ROUTINE_NAME_LIMIT))
        && routine.has("scheduledFor", bounded(TIME_LIMIT))
}

fn is_generation(media: &Record<'_>) -> bool {
    media.may_have("prompt", is_string)
        && media.has("aspectRatio", one_of(&["square", "portrait", "landscape"]))
        && media.may_have("error", is_string)
}

fn is_video(video: &Record<'_>) -> bool {
    is_generation(video)
        && video.may_have("durationSeconds", number(|seconds| seconds.is_finite() && seconds > 0.0))
        && video.may_have("resolution", bounded(40))
}

fn is_message_field(name: &str, value: Json<'_>) -> bool {
    match name {
        "id" | "turnId" | "senderAgentId" => is_identifier(value),
        "text" => is_string(value),
        "createdAt" => bounded(TIME_LIMIT)(value),
        "author" => one_of(&["user", "assistant", "agent", "system"])(value),
        "status" => one_of(&["streaming", "completed", "failed", "interrupted"])(value),
        "itemType" => bounded(INPUT_IDENTIFIER_LIMIT)(value),
        "source" => one_of(&["user", "assistant", "agent", "system", "routine"])(value),
        "senderMember" => record(is_sender)(value),
        "replyToMessageId" => nullable(is_identifier)(value),
        "attachments" => list(ATTACHMENTS_LIMIT, is_attachment)(value),
        "voiceRecording" => is_attachment(value),
        "delivery" => record(is_delivery)(value),
        "steered" => is_true(value),
        "exchange" => record(is_exchange)(value),
        "reaction" => nullable(is_full_text)(value),
        "reactions" => list(TEAM_MEMBERS_LIMIT, record(is_reaction))(value),
        "routine" => record(is_routine)(value),
        "imageGeneration" => record(|image| is_generation(image) && image.has("resolution", is_string))(value),
        "videoGeneration" => record(is_video)(value),
        "questionPrompt" => record(is_question_prompt)(value),
        "plan" => record(is_plan)(value),
        "subagents" => list(24, record(is_subagent))(value),
        "memoryChanges" => list(50, record(is_memory_change))(value),
        "instructionsChange" => record(is_instructions_change)(value),
        "skillSuggestion" => record(is_skill_suggestion)(value),
        "nearPayment" => record(is_payment)(value),
        "uiBlock" => record(is_block)(value),
        "trace" => is_turn_trace(value),
        _ => true,
    }
}

pub fn is_message(message: &Record<'_>) -> bool {
    REQUIRED_FIELDS.iter().all(|name| message.get(name).is_some())
        && message.fields().all(|(name, value)| is_message_field(name, value))
}
