use crate::js_text::{flag_field, list_field, optional_text, text_field};
use serde_json::{Map, Value, json};

type Fields = Map<String, Value>;

fn record(value: &Value) -> Result<&Fields, String> {
    value.as_object().ok_or_else(|| "invalidRecord".to_string())
}

pub fn delivery_outcome(input: &Fields) -> Result<Value, String> {
    let status = match text_field(input, "status")? {
        "failed" => "failed",
        "interrupted" => "interrupted",
        _ => "completed",
    };
    let has_failure = flag_field(input, "hasFailure")?;
    let has_notice = flag_field(input, "hasNotice")?;
    let reasons = list_field(input, "deliveries")?
        .iter()
        .map(|delivery| {
            let delivery = record(delivery)?;
            let shows_notice =
                text_field(delivery, "sender")? == "routine" || flag_field(delivery, "channel")?;
            Ok(match status {
                "failed" if has_failure => Some("failure"),
                "completed" if has_notice && shows_notice => Some("notice"),
                _ => None,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let recovers = flag_field(input, "sessionRefused")? || flag_field(input, "limited")?;
    let temporary = flag_field(input, "tokenRefused")? || flag_field(input, "temporaryCause")?;
    Ok(json!({
        "status": status,
        "reasons": reasons,
        "temporary": !recovers && temporary,
        "missingReason": if status == "failed" {
            "The provider gave no reason."
        } else {
            "The turn was stopped."
        },
    }))
}

pub fn end_notice(input: &Fields) -> Result<Value, String> {
    let (notice, suffix, continuation_line) = match optional_text(input, "continuation")? {
        Some("finishCheck") => return Ok(Value::Null),
        Some("compaction") => ("compaction", ":plan-continuation", true),
        Some("providerExit") => ("providerExit", ":plan-continuation", true),
        Some("plan") => ("plan", ":plan-continuation", true),
        Some(_) => ("nextStep", ":plan-continuation", true),
        None => match optional_text(input, "systemKey")? {
            Some("status.agent.planStopped") => {
                ("planStopped", text_field(input, "stoppedSuffix")?, true)
            }
            Some("status.agent.continuationLimitReached") => {
                ("limitReached", text_field(input, "stoppedSuffix")?, true)
            }
            _ if flag_field(input, "stopped")? => ("stopped", ":stopped", false),
            _ => return Ok(Value::Null),
        },
    };
    Ok(json!({
        "notice": notice,
        "id": format!("{}{suffix}", text_field(input, "turnId")?),
        "continuationLine": continuation_line,
    }))
}

pub fn restart_note(input: &Fields) -> Result<Value, String> {
    let deliveries = list_field(input, "deliveries")?;
    let mut routine = false;
    let mut result = false;
    let mut empty_answer = !deliveries.is_empty();
    for delivery in deliveries {
        let delivery = record(delivery)?;
        let restarted = flag_field(delivery, "restarted")?;
        let from_routine = flag_field(delivery, "routine")?;
        routine |= restarted && from_routine;
        result |= restarted && !from_routine;
        empty_answer &= !restarted
            && !flag_field(delivery, "continues")?
            && flag_field(delivery, "retriesEmptyAnswer")?;
    }
    if !routine && !result && !empty_answer {
        return Ok(Value::Null);
    }
    Ok(json!({ "routine": routine, "result": result, "emptyAnswer": empty_answer }))
}
