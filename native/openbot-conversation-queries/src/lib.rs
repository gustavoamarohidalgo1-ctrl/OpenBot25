use serde_json::{Map, Value};

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n'
            | '\u{000B}'
            | '\u{000C}'
            | '\r'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn is_integer(value: f64) -> bool {
    value.fract() == 0.0 && value.is_finite()
}

const INPUT_IDENTIFIER_LIMIT: usize = 128;
const ACCOUNT_NAME_LIMIT: usize = 120;
const ROUTINE_NAME_LIMIT: usize = 80;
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
const TRACE_STEP_LIMIT: usize = 500;
const TRACE_TEXT_LIMIT: usize = 500;
const TRACE_TIME_LIMIT: usize = 160;
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

fn js_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn is_bounded(value: &Value, limit: usize) -> bool {
    value.as_str().is_some_and(|text| js_len(text) <= limit)
}

fn is_identifier(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|text| !text.is_empty() && js_len(text) <= INPUT_IDENTIFIER_LIMIT)
}

fn map_identifier(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).is_some_and(is_identifier)
}

fn map_bounded(record: &Map<String, Value>, key: &str, limit: usize) -> bool {
    record.get(key).is_some_and(|value| is_bounded(value, limit))
}

fn map_string(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).is_some_and(Value::is_string)
}

fn field_one_of(record: &Map<String, Value>, key: &str, values: &[&str]) -> bool {
    record
        .get(key)
        .and_then(Value::as_str)
        .is_some_and(|text| values.contains(&text))
}

fn optional_field(record: &Map<String, Value>, key: &str, check: impl Fn(&Value) -> bool) -> bool {
    record.get(key).is_none_or(check)
}

fn nullable_bounded_field(record: &Map<String, Value>, key: &str, limit: usize) -> bool {
    match record.get(key) {
        Some(Value::Null) => true,
        Some(value) => is_bounded(value, limit),
        None => false,
    }
}

fn safe_nonnegative_integer(value: f64) -> bool {
    is_integer(value) && (0.0..=MAX_SAFE_INTEGER).contains(&value)
}

fn safe_nonnegative_integer_value(value: &Value) -> bool {
    value.as_f64().is_some_and(safe_nonnegative_integer)
}

fn is_image_size_value(value: &Value) -> bool {
    value
        .as_f64()
        .is_some_and(|number| is_integer(number) && number > 0.0 && number <= 100_000.0)
}

fn is_attachment_thumbhash(value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    let len = text.len();
    if !(6..=66).contains(&len) {
        return false;
    }
    let bytes = text.as_bytes();
    let mut end = len;
    let mut pad = 0;
    while end > 0 && bytes[end - 1] == b'=' && pad < 2 {
        end -= 1;
        pad += 1;
    }
    if !(6..=64).contains(&end) || len - end > 2 {
        return false;
    }
    bytes[..end]
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'))
}

fn is_attachment_summary(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_identifier(record, "id")
        && map_bounded(record, "name", ATTACHMENT_NAME_LIMIT)
        && record
            .get("size")
            .and_then(Value::as_f64)
            .is_some_and(|number| number.is_finite() && number >= 0.0)
        && field_one_of(record, "kind", &["image", "file"])
        && map_bounded(record, "mimeType", MIME_TYPE_LIMIT)
        && field_one_of(record, "previewKind", &["image", "pdf", "text", "none"])
        && match record.get("previewUrl") {
            Some(Value::Null) => true,
            Some(value) => is_bounded(value, AVATAR_URL_LIMIT),
            None => false,
        }
        && optional_field(record, "width", is_image_size_value)
        && optional_field(record, "height", is_image_size_value)
        && optional_field(record, "thumbhash", is_attachment_thumbhash)
}

fn is_conversation_message_sender(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_identifier(record, "id") && map_bounded(record, "name", ACCOUNT_NAME_LIMIT)
}

fn is_message_reaction(value: &Value) -> bool {
    value.as_str().is_some_and(|text| !text.is_empty())
}

fn is_conversation_reaction(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    let Some(actor) = record.get("actor").and_then(Value::as_object) else {
        return false;
    };
    record.get("emoji").is_some_and(is_message_reaction)
        && (actor.get("kind").and_then(Value::as_str) == Some("user")
            || (actor.get("kind").and_then(Value::as_str) == Some("agent")
                && actor
                    .get("agentId")
                    .and_then(Value::as_str)
                    .is_some_and(|text| !text.is_empty())))
}

fn is_queue_delivery_status(text: &str) -> bool {
    matches!(
        text,
        "queued" | "starting" | "running" | "completed" | "failed" | "interrupted" | "cancelled"
    )
}

fn is_position_value(value: &Value) -> bool {
    value.is_null()
        || value
            .as_f64()
            .is_some_and(|number| is_integer(number) && number >= 1.0)
}

fn is_conversation_delivery(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_identifier(record, "id")
        && record
            .get("status")
            .and_then(Value::as_str)
            .is_some_and(is_queue_delivery_status)
        && record.get("position").is_some_and(is_position_value)
}

fn is_agent_exchange_summary(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    field_one_of(record, "direction", &["incoming", "outgoing"])
        && map_identifier(record, "messageId")
        && map_identifier(record, "senderAgentId")
        && record
            .get("recipientAgentIds")
            .and_then(Value::as_array)
            .is_some_and(|items| {
                items.len() <= MESSAGE_RECIPIENTS_LIMIT && items.iter().all(is_identifier)
            })
        && match record.get("replyToMessageId") {
            Some(Value::Null) => true,
            Some(value) => is_identifier(value),
            None => false,
        }
        && record
            .get("deliveries")
            .and_then(Value::as_array)
            .is_some_and(|items| {
                items.len() <= MESSAGE_RECIPIENTS_LIMIT
                    && items.iter().all(|delivery| {
                        let Some(entry) = delivery.as_object() else {
                            return false;
                        };
                        map_identifier(entry, "id")
                            && map_identifier(entry, "recipientAgentId")
                            && entry
                                .get("status")
                                .and_then(Value::as_str)
                                .is_some_and(is_queue_delivery_status)
                            && entry.get("position").is_some_and(is_position_value)
                            && match entry.get("error") {
                                Some(Value::Null) => true,
                                Some(error) => is_bounded(error, MESSAGE_TEXT_LIMIT),
                                None => false,
                            }
                    })
            })
        && optional_field(record, "expectsReply", Value::is_boolean)
        && optional_field(record, "senderTaskId", is_identifier)
}

fn is_agent_prompt_question(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_bounded(record, "id", INPUT_IDENTIFIER_LIMIT)
        && map_bounded(record, "header", PROMPT_HEADER_LIMIT)
        && map_bounded(record, "question", PROMPT_QUESTION_LIMIT)
        && optional_field(record, "detail", |value| {
            is_bounded(value, PROMPT_QUESTION_LIMIT)
        })
        && record.get("isSecret").is_some_and(Value::is_boolean)
        && optional_field(record, "multiSelect", Value::is_boolean)
        && match record.get("options") {
            Some(Value::Null) => true,
            Some(Value::Array(items)) => {
                items.len() <= PROMPT_OPTIONS_LIMIT
                    && items.iter().all(|option| {
                        let Some(entry) = option.as_object() else {
                            return false;
                        };
                        map_bounded(entry, "label", PROMPT_OPTION_LABEL_LIMIT)
                            && map_bounded(entry, "description", PROMPT_OPTION_DESCRIPTION_LIMIT)
                    })
            }
            _ => false,
        }
}

fn is_agent_prompt_resolution(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    match record.get("status").and_then(Value::as_str) {
        Some("cancelled") | Some("expired") => true,
        Some("answered") => record
            .get("responses")
            .and_then(Value::as_object)
            .is_some_and(|responses| {
                responses.values().all(|response| {
                    let Some(entry) = response.as_object() else {
                        return false;
                    };
                    match entry.get("status").and_then(Value::as_str) {
                        Some("skipped") => true,
                        Some("answered") => optional_field(entry, "answers", |answers| {
                            answers
                                .as_array()
                                .is_some_and(|items| items.iter().all(Value::is_string))
                        }),
                        _ => false,
                    }
                })
            }),
        _ => false,
    }
}

fn is_conversation_question_prompt(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    record
        .get("requestId")
        .is_some_and(|value| value.is_number() || is_identifier(value))
        && record
            .get("questions")
            .and_then(Value::as_array)
            .is_some_and(|items| {
                items.len() <= PROMPT_QUESTIONS_LIMIT && items.iter().all(is_agent_prompt_question)
            })
        && match record.get("resolution") {
            Some(Value::Null) => true,
            Some(value) => is_agent_prompt_resolution(value),
            None => false,
        }
}

fn is_conversation_plan(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    let explanation = match record.get("explanation") {
        Some(Value::Null) => true,
        Some(value) => is_bounded(value, PROMPT_QUESTION_LIMIT),
        None => false,
    };
    explanation
        && record
            .get("steps")
            .and_then(Value::as_array)
            .is_some_and(|steps| {
                steps.len() <= 100
                    && steps.iter().all(|step| {
                        let Some(entry) = step.as_object() else {
                            return false;
                        };
                        map_identifier(entry, "id")
                            && map_bounded(entry, "text", PROMPT_QUESTION_LIMIT)
                            && optional_field(entry, "activeText", |value| {
                                is_bounded(value, PROMPT_QUESTION_LIMIT)
                            })
                            && field_one_of(entry, "status", &["pending", "inProgress", "completed"])
                    })
            })
}

fn is_conversation_subagents(value: &Value) -> bool {
    value.as_array().is_some_and(|items| {
        items.len() <= 24
            && items.iter().all(|item| {
                let Some(record) = item.as_object() else {
                    return false;
                };
                map_identifier(record, "id")
                    && map_bounded(record, "title", 300)
                    && nullable_bounded_field(record, "agentType", 80)
                    && nullable_bounded_field(record, "prompt", 2_000)
                    && field_one_of(record, "status", &["running", "completed", "failed", "stopped"])
                    && map_bounded(record, "startedAt", TRACE_TIME_LIMIT)
                    && nullable_bounded_field(record, "endedAt", TRACE_TIME_LIMIT)
                    && record
                        .get("steps")
                        .and_then(Value::as_array)
                        .is_some_and(|steps| {
                            steps.len() <= 40
                                && steps.iter().all(|step| {
                                    let Some(entry) = step.as_object() else {
                                        return false;
                                    };
                                    map_identifier(entry, "id")
                                        && field_one_of(
                                            entry,
                                            "kind",
                                            &[
                                                "thinking", "text", "search", "read", "edit",
                                                "command", "web", "tool",
                                            ],
                                        )
                                        && map_bounded(entry, "text", 500)
                                })
                        })
                    && nullable_bounded_field(record, "error", 500)
                    && matches!(record.get("background"), None | Some(Value::Bool(true)))
            })
    })
}

fn is_conversation_memory_changes(value: &Value) -> bool {
    value.as_array().is_some_and(|items| {
        items.len() <= 50
            && items.iter().all(|item| {
                let Some(record) = item.as_object() else {
                    return false;
                };
                map_identifier(record, "memoryId")
                    && field_one_of(record, "action", &["saved", "updated", "forgotten", "notChanged"])
                    && map_bounded(record, "text", AGENT_MEMORY_TEXT_LIMIT)
                    && optional_field(record, "previousText", |value| {
                        is_bounded(value, AGENT_MEMORY_TEXT_LIMIT)
                    })
            })
    })
}

fn is_agent_instructions_change(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_bounded(record, "before", AGENT_INSTRUCTIONS_FILE_LIMIT)
        && map_bounded(record, "after", AGENT_INSTRUCTIONS_FILE_LIMIT)
}

fn is_conversation_skill_suggestion(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    record.get("name").is_some_and(|name| {
        name.as_str()
            .is_some_and(|text| js_len(text) <= 200 && !js_trim(text).is_empty())
    })
}

fn is_conversation_ui_block(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    if record.get("version").and_then(Value::as_f64) != Some(1.0) {
        return false;
    }
    let Some(block_id) = record.get("blockId").and_then(Value::as_str) else {
        return false;
    };
    if block_id.is_empty()
        || block_id.len() > 64
        || block_id.starts_with('_')
        || !block_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'-'))
    {
        return false;
    }
    let Some(spec) = record.get("spec").and_then(Value::as_object) else {
        return false;
    };
    let Some(state) = record.get("state").and_then(Value::as_object) else {
        return false;
    };
    field_one_of(spec, "type", &["confirm", "quick_replies", "choice", "form"])
        && field_one_of(state, "status", &["pending", "answered", "expired", "closed"])
}

fn is_near_rule_domain(value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    if text.is_empty() || js_len(text) > 253 {
        return false;
    }
    let labels: Vec<&str> = text.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let suffix = labels[labels.len() - 1];
    if suffix.len() < 2
        || suffix.len() > 63
        || !suffix.bytes().all(|byte| byte.is_ascii_lowercase())
    {
        return false;
    }
    labels[..labels.len() - 1].iter().all(|label| {
        let bytes = label.as_bytes();
        !bytes.is_empty()
            && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
            && (bytes[bytes.len() - 1].is_ascii_lowercase()
                || bytes[bytes.len() - 1].is_ascii_digit())
            && bytes
                .iter()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
    })
}

fn is_near_transaction_hash(value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        (32..=64).contains(&text.len())
            && text.bytes().all(|byte| {
                matches!(
                    byte,
                    b'1'..=b'9' | b'A'..=b'H' | b'J'..=b'N' | b'P'..=b'Z' | b'a'..=b'k' | b'm'..=b'z'
                )
            })
    })
}

fn is_conversation_near_payment(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    record.get("domain").is_some_and(is_near_rule_domain)
        && map_bounded(record, "amount", 80)
        && map_bounded(record, "symbol", 160)
        && map_bounded(record, "reason", 500)
        && field_one_of(record, "state", &["sending", "paid", "rejected", "failed", "uncertain"])
        && record.get("automatic").is_some_and(Value::is_boolean)
        && match record.get("transactionHash") {
            Some(Value::Null) => true,
            Some(value) => is_near_transaction_hash(value),
            None => false,
        }
        && nullable_bounded_field(record, "detail", 1_000)
}

fn is_conversation_trace_step(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_identifier(record, "id")
        && field_one_of(record, "kind", &["reasoning", "tool", "message"])
        && optional_field(record, "text", |value| is_bounded(value, TRACE_TEXT_LIMIT))
        && optional_field(record, "command", |value| is_bounded(value, TRACE_TEXT_LIMIT))
        && optional_field(record, "error", |value| is_bounded(value, TRACE_TEXT_LIMIT))
        && match record.get("recipientAgentIds") {
            Some(Value::Array(items)) => {
                items.len() <= MESSAGE_RECIPIENTS_LIMIT && items.iter().all(is_identifier)
            }
            Some(_) => false,
            None => true,
        }
        && map_bounded(record, "startedAt", TRACE_TIME_LIMIT)
        && nullable_bounded_field(record, "endedAt", TRACE_TIME_LIMIT)
        && matches!(record.get("failed"), None | Some(Value::Bool(true)))
}

fn is_conversation_turn_trace(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_bounded(record, "startedAt", TRACE_TIME_LIMIT)
        && nullable_bounded_field(record, "endedAt", TRACE_TIME_LIMIT)
        && record
            .get("steps")
            .and_then(Value::as_array)
            .is_some_and(|steps| {
                steps.len() <= TRACE_STEP_LIMIT && steps.iter().all(is_conversation_trace_step)
            })
        && optional_field(record, "tokens", safe_nonnegative_integer_value)
        && optional_field(record, "cachedInput", safe_nonnegative_integer_value)
        && match record.get("costUsd") {
            None | Some(Value::Null) => true,
            Some(value) => value
                .as_f64()
                .is_some_and(|number| number.is_finite() && number >= 0.0),
        }
}

pub fn is_conversation_message(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_identifier(record, "id")
        && map_string(record, "text")
        && map_bounded(record, "createdAt", 160)
        && field_one_of(record, "author", &["user", "assistant", "agent", "system"])
        && field_one_of(record, "status", &["streaming", "completed", "failed", "interrupted"])
        && optional_field(record, "turnId", is_identifier)
        && optional_field(record, "itemType", |value| {
            is_bounded(value, INPUT_IDENTIFIER_LIMIT)
        })
        && match record.get("source") {
            None => true,
            Some(value) => {
                field_one_of(record, "source", &["user", "assistant", "agent", "system", "routine"])
                    && value.is_string()
            }
        }
        && optional_field(record, "senderAgentId", is_identifier)
        && optional_field(record, "senderMember", is_conversation_message_sender)
        && match record.get("replyToMessageId") {
            None | Some(Value::Null) => true,
            Some(value) => is_identifier(value),
        }
        && match record.get("attachments") {
            None => true,
            Some(Value::Array(items)) => {
                items.len() <= ATTACHMENTS_LIMIT && items.iter().all(is_attachment_summary)
            }
            Some(_) => false,
        }
        && optional_field(record, "voiceRecording", is_attachment_summary)
        && optional_field(record, "delivery", is_conversation_delivery)
        && matches!(record.get("steered"), None | Some(Value::Bool(true)))
        && optional_field(record, "exchange", is_agent_exchange_summary)
        && match record.get("reaction") {
            None | Some(Value::Null) => true,
            Some(value) => is_message_reaction(value),
        }
        && match record.get("reactions") {
            None => true,
            Some(Value::Array(items)) => {
                items.len() <= TEAM_MEMBERS_LIMIT && items.iter().all(is_conversation_reaction)
            }
            Some(_) => false,
        }
        && optional_field(record, "routine", |value| {
            let Some(entry) = value.as_object() else {
                return false;
            };
            map_identifier(entry, "routineId")
                && map_identifier(entry, "runId")
                && map_bounded(entry, "name", ROUTINE_NAME_LIMIT)
                && map_bounded(entry, "scheduledFor", 160)
        })
        && optional_field(record, "imageGeneration", |value| {
            let Some(entry) = value.as_object() else {
                return false;
            };
            optional_field(entry, "prompt", Value::is_string)
                && map_string(entry, "resolution")
                && field_one_of(entry, "aspectRatio", &["square", "portrait", "landscape"])
                && optional_field(entry, "error", Value::is_string)
        })
        && optional_field(record, "videoGeneration", |value| {
            let Some(entry) = value.as_object() else {
                return false;
            };
            optional_field(entry, "prompt", Value::is_string)
                && field_one_of(entry, "aspectRatio", &["square", "portrait", "landscape"])
                && optional_field(entry, "durationSeconds", |duration| {
                    duration
                        .as_f64()
                        .is_some_and(|number| number.is_finite() && number > 0.0)
                })
                && optional_field(entry, "resolution", |resolution| {
                    is_bounded(resolution, 40)
                })
                && optional_field(entry, "error", Value::is_string)
        })
        && optional_field(record, "questionPrompt", is_conversation_question_prompt)
        && optional_field(record, "plan", is_conversation_plan)
        && optional_field(record, "subagents", is_conversation_subagents)
        && optional_field(record, "memoryChanges", is_conversation_memory_changes)
        && optional_field(record, "instructionsChange", is_agent_instructions_change)
        && optional_field(record, "skillSuggestion", is_conversation_skill_suggestion)
        && optional_field(record, "uiBlock", is_conversation_ui_block)
        && optional_field(record, "nearPayment", is_conversation_near_payment)
        && optional_field(record, "trace", is_conversation_turn_trace)
}

const LEGACY_MESSAGE_KEYS: [(&str, &str); 4] = [
    ("botId", "agentId"),
    ("recipientBotId", "recipientAgentId"),
    ("recipientBotIds", "recipientAgentIds"),
    ("senderBotId", "senderAgentId"),
];

fn to_current_keys(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(to_current_keys).collect()),
        Value::Object(record) => {
            let mut result = Map::new();
            for (key, entry) in record {
                let current = LEGACY_MESSAGE_KEYS
                    .iter()
                    .find(|(legacy, _)| *legacy == key.as_str())
                    .map(|(_, renamed)| *renamed)
                    .unwrap_or(key.as_str());
                if current != key.as_str() && record.contains_key(current) {
                    continue;
                }
                let converted = if key == "kind" && entry == &Value::String("bot".to_string()) {
                    Value::String("agent".to_string())
                } else {
                    to_current_keys(entry)
                };
                result.insert(current.to_string(), converted);
            }
            Value::Object(result)
        }
        _ => value.clone(),
    }
}

fn without_empty_reply_ids(value: Value) -> Value {
    let Value::Object(mut record) = value else {
        return value;
    };
    let empty_reply = record
        .get("replyToMessageId")
        .and_then(Value::as_str)
        .is_some_and(str::is_empty);
    if empty_reply {
        record.insert("replyToMessageId".to_string(), Value::Null);
    }
    let exchange_empty = record
        .get("exchange")
        .and_then(Value::as_object)
        .and_then(|exchange| exchange.get("replyToMessageId"))
        .and_then(Value::as_str)
        .is_some_and(str::is_empty);
    if exchange_empty
        && let Some(Value::Object(mut exchange)) = record.get("exchange").cloned()
    {
        exchange.insert("replyToMessageId".to_string(), Value::Null);
        record.insert("exchange".to_string(), Value::Object(exchange));
    }
    Value::Object(record)
}

fn routine_name_in_limit(name: &str, limit: usize) -> String {
    if js_len(name) <= limit {
        return name.to_string();
    }
    let mut units = 0;
    for (offset, character) in name.char_indices() {
        units += character.len_utf16();
        if units > limit {
            return name[..offset].to_string();
        }
    }
    name.to_string()
}

fn with_routine_name_in_limit(value: Value, limit: usize) -> Value {
    let Value::Object(mut record) = value else {
        return value;
    };
    let Some(Value::Object(mut routine)) = record.get("routine").cloned() else {
        return Value::Object(record);
    };
    let Some(Value::String(name)) = routine.get("name").cloned() else {
        return Value::Object(record);
    };
    routine.insert(
        "name".to_string(),
        Value::String(routine_name_in_limit(&name, limit)),
    );
    record.insert("routine".to_string(), Value::Object(routine));
    Value::Object(record)
}

fn without_invalid_trace(value: Value) -> Value {
    let Value::Object(mut record) = value else {
        return value;
    };
    if record
        .get("trace")
        .is_some_and(|trace| !is_conversation_turn_trace(trace))
    {
        record.shift_remove("trace");
    }
    Value::Object(record)
}

pub fn current_conversation_message(value: &Value) -> Option<Value> {
    if let Some(record) = value.as_object()
        && !record.contains_key("senderBotId")
        && is_conversation_message(value)
    {
        return Some(value.clone());
    }
    converted_conversation_message(value)
}

pub fn converted_conversation_message(value: &Value) -> Option<Value> {
    let transformed = to_current_keys(value);
    let replies = without_empty_reply_ids(transformed);
    let truncated = with_routine_name_in_limit(replies, ROUTINE_NAME_LIMIT);
    let cleaned = without_invalid_trace(truncated);
    is_conversation_message(&cleaned).then_some(cleaned)
}
