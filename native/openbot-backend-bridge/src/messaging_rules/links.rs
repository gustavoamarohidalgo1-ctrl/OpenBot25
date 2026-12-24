use crate::js_text::{flag_field, optional_text, text_field};
use serde_json::{Map, Value};

const KELVIN_SIGN: char = '\u{212a}';
const LONG_S: char = '\u{17f}';

type Fields = Map<String, Value>;

pub fn link_step(input: &Fields) -> Result<Value, String> {
    let linked = flag_field(input, "linked")?;
    let finishing = flag_field(input, "finishing")?;
    let step = match text_field(input, "state")? {
        "open" if linked => Some("finish"),
        "logged_out" | "replaced" => Some("refused"),
        "unreachable" => Some("unavailable"),
        "stopped" if !finishing => Some("timeout"),
        _ => None,
    };
    Ok(step.map_or(Value::Null, Value::from))
}

pub fn pairing_code(input: &Fields) -> Result<Value, String> {
    let kept: String = text_field(input, "code")?
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(*ch, KELVIN_SIGN | LONG_S))
        .flat_map(char::to_uppercase)
        .collect();
    Ok(Value::String(kept))
}

pub fn ingress_connection(input: &Fields) -> Result<Value, String> {
    let linked = flag_field(input, "linked")?;
    let available = flag_field(input, "available")?;
    Ok(Value::from(match text_field(input, "ingress")? {
        "online" if available && linked => "connected",
        "online" if available => "not_linked",
        "connecting" => "connecting",
        _ => "relay_unavailable",
    }))
}

pub fn reconnect_route(input: &Fields) -> Result<Value, String> {
    let platform = text_field(input, "platform")?;
    if platform == "discord" && optional_text(input, "lastErrorCode")? == Some("invalid_token") {
        return Ok(Value::from("discordGuild"));
    }
    if optional_text(input, "liveState")? != Some("not_linked") {
        return Ok(Value::from("restart"));
    }
    let direct = !text_field(input, "workspaceId")?.starts_with('-');
    Ok(Value::from(match platform {
        "slack" => "slackWorkspace",
        "discord" => "discordGuild",
        "telegram" if direct => "telegramDirect",
        "telegram" => "telegramGroup",
        _ => "restart",
    }))
}
