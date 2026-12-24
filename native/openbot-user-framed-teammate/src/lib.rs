use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

struct FramedInput<'a> {
    sender_name: &'a str,
    sender_agent_id: &'a str,
    answer: Option<&'a str>,
    expects_reply: bool,
    steers_quiet_turn: bool,
    display_text: &'a str,
    user_language_line: &'a str,
    teammate_request_language_line: &'a str,
    result_format: &'a str,
    routine_no_update_tool: &'a str,
    message_id: &'a str,
}

fn framed_text(input: &FramedInput) -> Value {
    let sender_name = input.sender_name;
    let sender_agent_id = input.sender_agent_id;
    let answer = input.answer;
    let expects_reply = input.expects_reply;
    let steers_quiet_turn = input.steers_quiet_turn;
    let display_text = input.display_text;
    let user_language_line = input.user_language_line;
    let teammate_request_language_line = input.teammate_request_language_line;
    let result_format = input.result_format;
    let routine_no_update_tool = input.routine_no_update_tool;
    let message_id = input.message_id;
    let teammate = format!("Your teammate {sender_name} ({sender_agent_id})");
    let text = if answer == Some("repeat") {
        [
            format!(
                "{teammate} sent another result through OpenBot for a message that it already answered, and you already handled that result:"
            ),
            display_text.to_string(),
            "Tell the user only what is new in it, starting with the teammate's name. When nothing in it is new, do not mention it: the user already has this result. Send the teammate no acknowledgement."
                .to_string(),
            user_language_line.to_string(),
        ]
        .join("\n")
    } else if answer == Some("first") {
        [
            format!("{teammate} answered your message through OpenBot:"),
            display_text.to_string(),
            "Give the result to the user naturally, starting with the teammate's name. Send the teammate no acknowledgement; when the status is partial or blocked, finish or follow up the open part yourself."
                .to_string(),
            user_language_line.to_string(),
        ]
        .join("\n")
    } else if !expects_reply {
        let mut parts: Vec<String> = vec![
            format!(
                "{teammate} sent you this message through OpenBot. It needs no answer: send the teammate no reply or acknowledgement, but tell the user each new result or finding for their work."
            ),
        ];
        if steers_quiet_turn {
            parts.push(format!(
                "When nothing in it is new for the user, call the {routine_no_update_tool} tool instead of a written answer."
            ));
        }
        parts.push(user_language_line.to_string());
        parts.push(display_text.to_string());
        parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<String>>().join("\n")
    } else {
        [
            format!("{teammate} sent you this request through OpenBot:"),
            display_text.to_string(),
            format!(
                "Do it, then send the result to {sender_name} with openbot.send_message: recipientAgentIds [\"{sender_agent_id}\"], replyToMessageId \"{message_id}\", expectsReply false. {result_format}"
            ),
            teammate_request_language_line.to_string(),
        ]
        .join("\n")
    };
    Value::String(text)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "userFramedTeammateAll" => {
            let field = |key: &str| request.get(key).and_then(Value::as_str).unwrap_or("");
            let input = FramedInput {
                sender_name: field("senderName"),
                sender_agent_id: field("senderAgentId"),
                answer: request.get("answer").and_then(Value::as_str),
                expects_reply: request.get("expectsReply").and_then(Value::as_bool).unwrap_or(false),
                steers_quiet_turn: request.get("steersQuietTurn").and_then(Value::as_bool).unwrap_or(false),
                display_text: field("displayText"),
                user_language_line: field("userLanguageLine"),
                teammate_request_language_line: field("teammateRequestLanguageLine"),
                result_format: field("resultFormat"),
                routine_no_update_tool: field("routineNoUpdateTool"),
                message_id: field("messageId"),
            };
            value_result(framed_text(&input))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_user_framed_teammate_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_user_framed_teammate_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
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
