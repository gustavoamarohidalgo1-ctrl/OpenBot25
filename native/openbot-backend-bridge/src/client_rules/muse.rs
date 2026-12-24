use super::Fields;
use crate::js_text::{list_field, record_field, text_field, utf16_len};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

const SHORTEST_SECRET: usize = 4;
const DETAIL_LIMIT: usize = 200;
const KNOWN_FAILURES: [&str; 20] = [
    "museBusy",
    "museCompactRejected",
    "museEmptyInput",
    "museHistoryMismatch",
    "museHistoryMissing",
    "museHistoryOwner",
    "museHistoryRequired",
    "museHistoryStalled",
    "museInvalidProtocol",
    "museMcpRequired",
    "museNativeWindows",
    "museNoActiveTurn",
    "museNotStarted",
    "museProtocolVersion",
    "museSessionMismatch",
    "museStartStopped",
    "museStartTimeout",
    "museTurnMismatch",
    "museUnexpectedProvider",
    "museUnknownSession",
];

static MODEL_UNAVAILABLE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    bounded(
        r"model[^\w\n\r\u{2028}\u{2029}](?:[^\n\r\u{2028}\u{2029}]{0,78}[^\w\n\r\u{2028}\u{2029}])?does not exist or you lack access",
    )
});
static CREDENTIAL_REFUSED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    bounded(
        r"(?:40[123]|unauthori[sz]ed|forbidden|payment required|billing|invalid[ _-]?(?:api[ _-]?)?key|api[ _-]?key)",
    )
});

fn bounded(pattern: &str) -> Option<Regex> {
    let pattern = format!(r"(?i)(?:^|[^\w]){pattern}(?:$|[^\w])");
    Regex::new(&pattern.replace(r"\w", r"0-9A-Za-z_")).ok()
}

fn matches(pattern: &Option<Regex>, text: &str) -> bool {
    pattern
        .as_ref()
        .is_some_and(|pattern| pattern.is_match(text))
}

pub fn failure_key(input: &Fields) -> Result<Value, String> {
    let message = text_field(input, "message")?;
    let known = text_field(input, "kind")? == "known" && KNOWN_FAILURES.contains(&message);
    Ok(if known {
        Value::from(format!("error.provider.{message}"))
    } else {
        Value::Null
    })
}

pub fn turn_failure(input: &Fields) -> Result<Value, String> {
    let message = text_field(input, "message")?;
    let set = |key: &str| input.get(key) == Some(&Value::Bool(true));
    if matches(&MODEL_UNAVAILABLE, message) {
        return Ok(json!({
            "key": "error.provider.museModelUnavailable",
            "detail": shortened(message),
        }));
    }
    let refused = set("unexplained") || matches(&CREDENTIAL_REFUSED, message);
    if set("hasApiKey") && refused {
        return Ok(json!({ "key": "error.provider.museSavedKeyFailed", "detail": message }));
    }
    Ok(Value::Null)
}

fn shortened(text: &str) -> String {
    if text.chars().count() <= DETAIL_LIMIT {
        return text.to_string();
    }
    text.chars()
        .take(DETAIL_LIMIT - 1)
        .chain(['\u{2026}'])
        .collect()
}

pub fn redaction_values(input: &Fields) -> Result<Value, String> {
    let secrets = list_field(input, "secrets")?;
    Ok(secrets
        .iter()
        .filter_map(Value::as_str)
        .flat_map(|secret| [secret.to_string(), json_escaped(secret)])
        .filter(|secret| utf16_len(secret) >= SHORTEST_SECRET)
        .map(Value::from)
        .collect())
}

fn json_escaped(text: &str) -> String {
    let quoted = Value::from(text).to_string();
    quoted[1..quoted.len() - 1].to_string()
}

pub fn holdback(input: &Fields) -> Result<Value, String> {
    let text = text_field(input, "text")?;
    let secrets = list_field(input, "secrets")?;
    let split = secrets
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|secret| started_secret(text, secret))
        .min()
        .unwrap_or(text.len());
    Ok(json!({ "shown": &text[..split], "held": &text[split..] }))
}

fn started_secret(text: &str, secret: &str) -> Option<usize> {
    text.char_indices()
        .rev()
        .map(|(start, _)| start)
        .take_while(|start| text.len() - start < secret.len())
        .filter(|start| secret.starts_with(&text[*start..]))
        .last()
}

pub fn thread_item(input: &Fields) -> Result<Value, String> {
    let texts = record_field(input, "texts")?;
    let kind = text_field(input, "kind")?;
    let shown = |key: &str| texts.get(key).and_then(Value::as_str);
    let mut item = json!({
        "type": kind,
        "id": text_field(input, "id")?,
        "status": text_field(input, "status")?,
    });
    let fields = match kind {
        "agentMessage" => json!({ "text": shown("text").unwrap_or("") }),
        "userMessage" => {
            let text = without_turn_context(shown("text").unwrap_or(""))?;
            json!({ "content": [{ "type": "inputText", "text": text }] })
        }
        "reasoning" => json!({ "summary": summary(texts) }),
        "userShell" | "commandExecution" => json!({
            "type": "commandExecution",
            "command": shown("commandText").unwrap_or(""),
            "aggregatedOutput": shown("output").unwrap_or(""),
            "exitCode": input.get("exitCode"),
        }),
        "compaction" => json!({ "type": "contextCompaction" }),
        _ => json!({
            "type": "mcpToolCall",
            "server": "muse",
            "tool": shown("tool").unwrap_or(kind),
            "arguments": shown("args").unwrap_or(""),
            "result": shown("output").or_else(|| shown("text")).unwrap_or(""),
            "error": shown("failureReason"),
        }),
    };
    if let (Some(item), Value::Object(fields)) = (item.as_object_mut(), fields) {
        item.extend(fields);
    }
    Ok(item)
}

fn summary(texts: &Fields) -> Vec<Value> {
    (0..)
        .map_while(|index| texts.get(&format!("summary.{index}")))
        .map(|text| json!({ "type": "summaryText", "text": text }))
        .collect()
}

fn without_turn_context(text: &str) -> Result<Value, String> {
    let request = json!({ "op": "withoutTurnContext", "text": text });
    openbot_instruction_updates::run(request).map(|shown| shown["value"].clone())
}
