use crate::js_text::{
    flag_field, list_field, number_field, number_value, optional_text, text_field, utf16_len,
    utf16_slice,
};
use serde_json::{Map, Value, json};

const REPLACED_WAIT_MS: f64 = 60_000.0;
const RATE_LIMIT_WAIT_MS: f64 = 60_000.0;
const RETRY_BASE_MS: f64 = 2_000.0;
const RETRY_LIMIT_MS: f64 = 60_000.0;
const RETRY_STEPS: f64 = 5.0;
const INVALID_TOKEN: f64 = 100.0;
const MISSING_AUTHORIZATION: f64 = 190.0;

type Fields = Map<String, Value>;

pub fn status_text(input: &Fields) -> Result<Value, String> {
    let text = text_field(input, "text")?;
    let actions = list_field(input, "actions")?;
    let has = |action: &str| actions.iter().any(|item| item.as_str() == Some(action));
    let approval_menu = text_field(input, "approvalMenu")?;
    let stop_menu = text_field(input, "stopMenu")?;
    let mut menu = Vec::new();
    if has("accept") && has("decline") && !approval_menu.is_empty() {
        menu.push(approval_menu);
    }
    if has("stop") && !stop_menu.is_empty() {
        menu.push(stop_menu);
    }
    let menu_length: usize = menu.iter().map(|line| utf16_len(line) + 2).sum();
    let room = (number_field(input, "limit")? - menu_length as f64).max(0.0) as usize;
    let mut parts = vec![utf16_slice(text, 0, room)];
    parts.extend(menu.into_iter().map(str::to_string));
    Ok(Value::String(parts.join("\n\n")))
}

pub fn inbound(input: &Fields) -> Result<Value, String> {
    let id = text_field(input, "id")?;
    let from = text_field(input, "from")?;
    let files = list_field(input, "files")?;
    let text = match optional_text(input, "body")? {
        Some(body) => body,
        None => optional_text(input, "caption")?.unwrap_or(""),
    };
    if text.is_empty() && files.is_empty() {
        return Ok(Value::Null);
    }
    let remembered_text = if text.is_empty() {
        let names: Vec<&str> = files
            .iter()
            .map(|file| file.get("name").and_then(Value::as_str))
            .collect::<Option<_>>()
            .ok_or_else(|| "invalidField:files.name".to_string())?;
        names.join(", ")
    } else {
        text.to_string()
    };
    Ok(json!({
        "rememberedText": remembered_text,
        "message": {
            "dedupKey": format!("{from}:{id}"),
            "platformChannelId": from,
            "threadKey": text_field(input, "threadKey")?,
            "target": { "platformChannelId": from, "replyThreadId": null },
            "platformMessageId": id,
            "isDirect": true,
            "requiresLink": false,
            "authorId": from,
            "text": text,
            "mentionedUserIds": [],
            "files": files,
        },
    }))
}

pub fn poll_failure(input: &Fields) -> Result<Value, String> {
    let failures = number_field(input, "failures")?;
    let step = |report: &str, wait_ms: Option<f64>, failures: f64| {
        json!({
            "report": report,
            "waitMs": wait_ms.map(number_value),
            "failures": number_value(failures),
        })
    };
    if flag_field(input, "invalidToken")? {
        return Ok(step("invalid_token", None, failures));
    }
    if flag_field(input, "pollReplaced")? {
        return Ok(step("error", Some(REPLACED_WAIT_MS), failures));
    }
    if flag_field(input, "rateLimited")? {
        return Ok(step("rate_limited", Some(RATE_LIMIT_WAIT_MS), failures));
    }
    let failures = failures + 1.0;
    let wait_ms = RETRY_BASE_MS * 2f64.powf(failures.min(RETRY_STEPS));
    Ok(step(
        "reconnecting",
        Some(wait_ms.min(RETRY_LIMIT_MS)),
        failures,
    ))
}

pub fn api_failure(input: &Fields) -> Result<Value, String> {
    let status = number_field(input, "status")?;
    let code = input.get("code").and_then(Value::as_f64);
    let refused = status == 401.0
        || code == Some(MISSING_AUTHORIZATION)
        || status == 400.0
            && code == Some(INVALID_TOKEN)
            && text_field(input, "operation")? == "updates";
    Ok(Value::from(if refused { "invalidToken" } else { "api" }))
}
