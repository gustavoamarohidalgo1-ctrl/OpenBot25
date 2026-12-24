use crate::js_text::{
    flag_field, input_fields, js_trim_start, list_field, number_field, optional_text, record_field,
    reply, text_field, utf16_len,
};
use serde_json::{Map, Value, json};

const ACCOUNT_CHECK_INTERVAL_MS: f64 = 300_000.0;
const GEMINI_KEY_VARIABLE: &str = "GEMINI_API_KEY";

type Fields = Map<String, Value>;

pub fn run(request: Value) -> Result<Value, String> {
    let input = input_fields(&request)?;
    let value = match request.get("op").and_then(Value::as_str).unwrap_or("") {
        "providerRules.signInRefusal" => sign_in_refusal(input)?,
        "providerRules.signedInPlan" => signed_in_plan(input)?,
        "providerRules.dueAccountChecks" => due_account_checks(input)?,
        "providerRules.piFailureSignals" => pi_failure_signals(input)?,
        "providerRules.museServers" => muse_servers(input)?,
        "providerRules.antigravityEnvironment" => antigravity_environment(input)?,
        "providerRules.grokAuthMethod" => grok_auth_method(input)?,
        _ => return Err("unknownOperation".to_string()),
    };
    Ok(reply(value))
}

fn sign_in_refusal(input: &Fields) -> Result<Value, String> {
    let supported = flag_field(input, "supported")?;
    let takes_key = flag_field(input, "takesKey")?;
    let cli_found = flag_field(input, "cliFound")?;
    let code_requested = flag_field(input, "codeRequested")?;
    let code_flow = optional_text(input, "codeFlow")?;
    let code_piped = flag_field(input, "codePiped")?;
    let paste_supported = flag_field(input, "pasteSupported")?;
    let refusal = if !supported {
        "unsupported"
    } else if takes_key {
        "needsKey"
    } else if !cli_found {
        "needsConnection"
    } else if !code_requested {
        return Ok(Value::Null);
    } else {
        match code_flow {
            None => "noCodeSignIn",
            Some("paste") if !code_piped && !paste_supported => "codeLoginUnsupported",
            Some(_) => return Ok(Value::Null),
        }
    };
    Ok(Value::from(refusal))
}

fn signed_in_plan(input: &Fields) -> Result<Value, String> {
    let account_type = text_field(input, "accountType")?;
    let key_account_type = optional_text(input, "keyAccountType")?;
    let uses_api_key = flag_field(input, "hasOwnKey")?
        || key_account_type.is_some_and(|kind| kind == account_type);
    let checks_key =
        flag_field(input, "afterSignIn")? && uses_api_key && key_account_type.is_some();
    let reads_usage =
        flag_field(input, "reportsUsage")? && !flag_field(input, "keyAccount")? && !uses_api_key;
    Ok(json!({
        "usesApiKey": uses_api_key,
        "checksKey": checks_key,
        "readsUsage": reads_usage,
    }))
}

fn due_account_checks(input: &Fields) -> Result<Value, String> {
    let now = number_field(input, "nowMs")?;
    let mut due = Vec::new();
    for (index, item) in list_field(input, "accounts")?.iter().enumerate() {
        let account = item.as_object().ok_or("invalidField:accounts")?;
        let checked_at = account
            .get("checkedAt")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        if !flag_field(account, "busy")? && now - checked_at >= ACCOUNT_CHECK_INTERVAL_MS {
            due.push(Value::from(index));
        }
    }
    Ok(Value::Array(due))
}

fn is_word(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn is_folded_word(ch: char) -> bool {
    is_word(ch) || matches!(ch, '\u{17f}' | '\u{212a}')
}

fn after_word<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    text.strip_prefix(word)
        .filter(|rest| !rest.starts_with(is_word))
}

fn leading_status(text: &str) -> Option<u32> {
    let digits = text.get(..3)?;
    let known = digits.starts_with(|ch| ('1'..='5').contains(&ch))
        && digits.bytes().all(|byte| byte.is_ascii_digit());
    let rest = &text[3..];
    let ended = rest.strip_prefix(':').unwrap_or(rest).starts_with(' ');
    if known && ended {
        digits.parse().ok()
    } else {
        None
    }
}

fn is_stop_error(text: &str) -> bool {
    let returned = text.strip_prefix("Provider returned ").map(|rest| {
        rest.strip_prefix("an ")
            .or_else(|| rest.strip_prefix("a "))
            .unwrap_or(rest)
    });
    after_word(text, "Provider finish_reason: error").is_some()
        || after_word(text, "Stream ended without finish_reason").is_some()
        || returned.is_some_and(|rest| after_word(rest, "error").is_some())
}

fn names_affordable_amount(text: &str) -> bool {
    const PHRASE: &str = "can only afford";
    let lower = text.to_ascii_lowercase();
    lower.match_indices(PHRASE).any(|(at, _)| {
        !lower[..at].ends_with(is_folded_word)
            && !lower[at + PHRASE.len()..].starts_with(is_folded_word)
    })
}

fn pi_failure_signals(input: &Fields) -> Result<Value, String> {
    let message = text_field(input, "message")?;
    let key_text = if !flag_field(input, "ownKey")? {
        None
    } else if after_word(message, "401").is_some() {
        Some("error.provider.keyProviderRefused")
    } else if after_word(message, "402").is_none() {
        None
    } else if names_affordable_amount(message) {
        Some("error.provider.keyProviderLowCredit")
    } else {
        Some("error.provider.keyProviderNoBalance")
    };
    let refused_at = after_word(message, "403").map(|rest| {
        let reason = js_trim_start(rest.strip_prefix(':').unwrap_or(rest));
        utf16_len(message) - utf16_len(reason)
    });
    Ok(json!({
        "status": leading_status(message),
        "stopped": is_stop_error(message),
        "keyText": key_text,
        "refusedReasonAt": refused_at,
    }))
}

fn named_values(server: &Fields, key: &str) -> Result<Value, String> {
    let mut values = Map::new();
    for item in list_field(server, key)? {
        let entry = item.as_object().ok_or(format!("invalidField:{key}"))?;
        values.insert(
            text_field(entry, "name")?.to_string(),
            Value::from(text_field(entry, "value")?),
        );
    }
    Ok(Value::Object(values))
}

fn muse_server(server: &Fields, mode: &str) -> Result<Value, String> {
    if server.contains_key("url") {
        return Ok(json!({
            "transport": "streamableHttp",
            "mode": mode,
            "url": text_field(server, "url")?,
            "headers": named_values(server, "headers")?,
        }));
    }
    Ok(json!({
        "transport": "stdio",
        "mode": mode,
        "command": text_field(server, "command")?,
        "args": list_field(server, "args")?,
        "env": named_values(server, "env")?,
    }))
}

fn muse_servers(input: &Fields) -> Result<Value, String> {
    let mut servers = Map::new();
    for mode in ["optional", "required"] {
        for item in list_field(input, mode)? {
            let server = item.as_object().ok_or(format!("invalidField:{mode}"))?;
            servers.insert(
                text_field(server, "name")?.to_string(),
                muse_server(server, mode)?,
            );
        }
    }
    Ok(Value::Object(servers))
}

fn antigravity_environment(input: &Fields) -> Result<Value, String> {
    let account = record_field(input, "account")?;
    let mut environment = record_field(input, "agent")?.clone();
    environment.extend(account.clone());
    if let Some(key) = optional_text(input, "savedKey")?.filter(|key| !key.is_empty()) {
        environment.insert(GEMINI_KEY_VARIABLE.to_string(), Value::from(key));
    }
    environment.extend(record_field(input, "provider")?.clone());
    if let Some(key) = optional_text(account, GEMINI_KEY_VARIABLE)?.filter(|key| !key.is_empty()) {
        environment.insert(GEMINI_KEY_VARIABLE.to_string(), Value::from(key));
    }
    Ok(Value::Object(environment))
}

fn grok_auth_method(input: &Fields) -> Result<Value, String> {
    let signed_in = flag_field(input, "signedIn")?;
    let preferred = if flag_field(input, "keySet")? && !signed_in {
        "xai.api_key"
    } else {
        "cached_token"
    };
    let offered = list_field(input, "methodIds")?;
    let chosen = [preferred, "cached_token"]
        .into_iter()
        .find(|method| offered.iter().any(|id| id.as_str() == Some(method)));
    Ok(Value::from(chosen))
}
