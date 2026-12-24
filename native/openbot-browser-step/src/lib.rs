use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const IDENTIFIER_MAX: usize = 128;
const BROWSER_URL_MAX: usize = 8_192;
const BROWSER_ACTION_TEXT_MAX: usize = 50_000;
const BROWSER_COORDINATE_MAX: f64 = 100_000.0;
const TIMEOUT_MAX: f64 = 30_000.0;
const EXPRESSION_MAX: usize = 64_000;
const SELECT_VALUES_MAX: usize = 100;
const SELECT_VALUE_MAX: usize = 1_000;

fn is_js_whitespace(ch: char) -> bool {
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
    let start = text.find(|ch| !is_js_whitespace(ch)).unwrap_or(text.len());
    let rest = &text[start..];
    let end = match rest.rfind(|ch| !is_js_whitespace(ch)) {
        Some(index) => index + rest[index..].chars().next().map_or(0, char::len_utf8),
        None => 0,
    };
    &rest[..end]
}

fn code_points(text: &str) -> usize {
    text.chars().count()
}

fn required_string(value: &Value, max: usize) -> Option<Value> {
    let text = value.as_str()?;
    let length = code_points(text);
    if length < 1 || length > max || js_trim(text).is_empty() {
        return None;
    }
    Some(Value::String(text.to_string()))
}

fn non_blank_string(value: &Value, max: usize) -> Option<Value> {
    let text = value.as_str()?;
    if code_points(text) > max {
        return None;
    }
    let trimmed = js_trim(text);
    if trimmed.is_empty() {
        return None;
    }
    Some(Value::String(trimmed.to_string()))
}

fn plain_string(value: &Value, min: usize, max: usize) -> Option<Value> {
    let text = value.as_str()?;
    let length = code_points(text);
    if length < min || length > max {
        return None;
    }
    Some(value.clone())
}

fn number_in(value: &Value, min: f64, max: f64) -> Option<Value> {
    let number = value.as_f64()?;
    if !number.is_finite() || number < min || number > max {
        return None;
    }
    Some(value.clone())
}

fn int_in(value: &Value, min: f64, max: f64) -> Option<Value> {
    let number = value.as_f64()?;
    if !number.is_finite() || number.fract() != 0.0 || number < min || number > max {
        return None;
    }
    Some(value.clone())
}

fn enum_string(value: &Value, allowed: &[&str]) -> Option<Value> {
    let text = value.as_str()?;
    if allowed.contains(&text) {
        Some(value.clone())
    } else {
        None
    }
}

fn bool_value(value: &Value) -> Option<Value> {
    value.as_bool()?;
    Some(value.clone())
}

fn optional_field(
    map: &Map<String, Value>,
    out: &mut Map<String, Value>,
    key: &str,
    validate: impl Fn(&Value) -> Option<Value>,
) -> Option<()> {
    match map.get(key) {
        None => Some(()),
        Some(value) => {
            let checked = validate(value)?;
            out.insert(key.to_string(), checked);
            Some(())
        }
    }
}

fn required_field(
    map: &Map<String, Value>,
    out: &mut Map<String, Value>,
    key: &str,
    validate: impl Fn(&Value) -> Option<Value>,
) -> Option<()> {
    let value = map.get(key)?;
    let checked = validate(value)?;
    out.insert(key.to_string(), checked);
    Some(())
}

fn timeout_field(map: &Map<String, Value>, out: &mut Map<String, Value>) -> Option<()> {
    optional_field(map, out, "timeoutMs", |value| int_in(value, 0.0, TIMEOUT_MAX))
}

fn target_nth(map: &Map<String, Value>, out: &mut Map<String, Value>) -> Option<()> {
    optional_field(map, out, "nth", |value| int_in(value, 0.0, 49.0))
}

fn target_exact(map: &Map<String, Value>, out: &mut Map<String, Value>) -> Option<()> {
    optional_field(map, out, "exact", bool_value)
}

fn target_value(value: &Value) -> Option<Value> {
    let map = value.as_object()?;
    let kind = map.get("kind")?.as_str()?;
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    match kind {
        "ref" => {
            required_field(map, &mut out, "ref", |item| plain_string(item, 1, IDENTIFIER_MAX))?;
            let revision = map.get("revision")?;
            let number = revision.as_f64()?;
            if !number.is_finite() || number.fract() != 0.0 || number < 0.0 {
                return None;
            }
            out.insert("revision".to_string(), revision.clone());
        }
        "role" => {
            required_field(map, &mut out, "role", |item| non_blank_string(item, 64))?;
            optional_field(map, &mut out, "name", |item| non_blank_string(item, 500))?;
            target_exact(map, &mut out)?;
            target_nth(map, &mut out)?;
        }
        "text" => {
            required_field(map, &mut out, "text", |item| non_blank_string(item, 500))?;
            target_exact(map, &mut out)?;
            target_nth(map, &mut out)?;
        }
        "css" => {
            required_field(map, &mut out, "selector", |item| {
                non_blank_string(item, 2_000)
            })?;
            target_nth(map, &mut out)?;
        }
        "point" => {
            required_field(map, &mut out, "x", |item| {
                number_in(item, 0.0, BROWSER_COORDINATE_MAX)
            })?;
            required_field(map, &mut out, "y", |item| {
                number_in(item, 0.0, BROWSER_COORDINATE_MAX)
            })?;
        }
        _ => return None,
    }
    Some(Value::Object(out))
}

fn modifiers_value(value: &Value) -> Option<Value> {
    let items = value.as_array()?;
    if items.is_empty() || items.len() > 4 {
        return None;
    }
    for item in items {
        enum_string(item, &["Alt", "Control", "Meta", "Shift"])?;
    }
    Some(value.clone())
}

fn select_values_value(value: &Value) -> Option<Value> {
    let items = value.as_array()?;
    if items.is_empty() || items.len() > SELECT_VALUES_MAX {
        return None;
    }
    for item in items {
        plain_string(item, 0, SELECT_VALUE_MAX)?;
    }
    Some(value.clone())
}

fn navigate_fields(map: &Map<String, Value>, out: &mut Map<String, Value>) -> Option<()> {
    optional_field(map, out, "url", |item| required_string(item, BROWSER_URL_MAX))?;
    optional_field(map, out, "direction", |item| {
        enum_string(item, &["back", "forward", "reload"])
    })?;
    timeout_field(map, out)
}

fn click_fields(map: &Map<String, Value>, out: &mut Map<String, Value>) -> Option<()> {
    required_field(map, out, "target", target_value)?;
    timeout_field(map, out)?;
    optional_field(map, out, "button", |item| {
        enum_string(item, &["left", "middle", "right"])
    })?;
    optional_field(map, out, "clickCount", |item| int_in(item, 1.0, 2.0))?;
    optional_field(map, out, "modifiers", modifiers_value)
}

fn hover_fields(map: &Map<String, Value>, out: &mut Map<String, Value>) -> Option<()> {
    required_field(map, out, "target", target_value)?;
    timeout_field(map, out)
}

fn parse_step(value: &Value) -> Option<Value> {
    let map = value.as_object()?;
    let action = map.get("action")?.as_str()?;
    let allowed: &[&str] = match action {
        "navigate" => &["action", "url", "direction", "timeoutMs"],
        "click" => &["action", "target", "timeoutMs", "button", "clickCount", "modifiers"],
        "type" => &["action", "target", "timeoutMs", "text", "mode", "submit"],
        "press" => &["action", "key", "target", "timeoutMs"],
        "hover" => &["action", "target", "timeoutMs"],
        "scroll" => &["action", "target", "deltaX", "deltaY", "timeoutMs"],
        "select_option" => &["action", "target", "timeoutMs", "values"],
        "set_checked" => &["action", "target", "timeoutMs", "checked"],
        "wait_for" => &["action", "target", "text", "url", "state", "timeoutMs"],
        "evaluate" => &["action", "expression", "awaitPromise", "timeoutMs"],
        "snapshot" => &["action"],
        "sleep" => &["action", "ms"],
        _ => return None,
    };
    if map.keys().any(|key| !allowed.contains(&key.as_str())) {
        return None;
    }
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String(action.to_string()));
    match action {
        "navigate" => navigate_fields(map, &mut out)?,
        "click" => click_fields(map, &mut out)?,
        "type" => {
            optional_field(map, &mut out, "target", target_value)?;
            timeout_field(map, &mut out)?;
            required_field(map, &mut out, "text", |item| {
                plain_string(item, 0, BROWSER_ACTION_TEXT_MAX)
            })?;
            optional_field(map, &mut out, "mode", |item| {
                enum_string(item, &["replace", "append"])
            })?;
            optional_field(map, &mut out, "submit", bool_value)?;
        }
        "press" => {
            required_field(map, &mut out, "key", |item| required_string(item, 128))?;
            optional_field(map, &mut out, "target", target_value)?;
            timeout_field(map, &mut out)?;
        }
        "hover" => hover_fields(map, &mut out)?,
        "scroll" => {
            optional_field(map, &mut out, "target", target_value)?;
            optional_field(map, &mut out, "deltaX", |item| {
                number_in(item, -100_000.0, 100_000.0)
            })?;
            optional_field(map, &mut out, "deltaY", |item| {
                number_in(item, -100_000.0, 100_000.0)
            })?;
            timeout_field(map, &mut out)?;
        }
        "select_option" => {
            hover_fields(map, &mut out)?;
            required_field(map, &mut out, "values", select_values_value)?;
        }
        "set_checked" => {
            hover_fields(map, &mut out)?;
            required_field(map, &mut out, "checked", bool_value)?;
        }
        "wait_for" => {
            optional_field(map, &mut out, "target", target_value)?;
            optional_field(map, &mut out, "text", |item| required_string(item, 2_000))?;
            optional_field(map, &mut out, "url", |item| required_string(item, BROWSER_URL_MAX))?;
            optional_field(map, &mut out, "state", |item| {
                enum_string(item, &["load", "domcontentloaded", "dom-quiet"])
            })?;
            timeout_field(map, &mut out)?;
        }
        "evaluate" => {
            required_field(map, &mut out, "expression", |item| {
                let text = item.as_str()?;
                let length = code_points(text);
                if !(1..=EXPRESSION_MAX).contains(&length) || js_trim(text).is_empty() {
                    return None;
                }
                Some(item.clone())
            })?;
            optional_field(map, &mut out, "awaitPromise", bool_value)?;
            timeout_field(map, &mut out)?;
        }
        "snapshot" => {}
        "sleep" => {
            required_field(map, &mut out, "ms", |item| int_in(item, 0.0, 25_000.0))?;
        }
        _ => return None,
    }
    Some(Value::Object(out))
}

fn identifier_value(value: &Value) -> Option<Value> {
    plain_string(value, 1, IDENTIFIER_MAX)
}

fn revision_value(value: &Value) -> Option<Value> {
    int_in(value, 0.0, f64::MAX)
}

fn vault_text_value(value: &Value) -> Option<Value> {
    plain_string(value, 0, 512)
}

fn country_value(value: &Value) -> Option<Value> {
    let text = value.as_str()?;
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() || (chars.len() == 2 && chars.iter().all(char::is_ascii_alphabetic)) {
        Some(value.clone())
    } else {
        None
    }
}

fn trimmed_range_value(value: &Value, min: usize, max: usize) -> Option<Value> {
    let text = value.as_str()?;
    let trimmed = js_trim(text);
    let length = code_points(trimmed);
    if length < min || length > max {
        return None;
    }
    Some(Value::String(trimmed.to_string()))
}

fn near_domain_value(value: &Value) -> Option<Value> {
    let text = value.as_str()?;
    let length = code_points(text);
    if length < 1 || length > 253 {
        return None;
    }
    let labels: Vec<&str> = text.split('.').collect();
    if labels.len() < 2 {
        return None;
    }
    let last = labels[labels.len() - 1];
    if last.len() < 2
        || last.len() > 63
        || !last.chars().all(|ch| ch.is_ascii_lowercase())
    {
        return None;
    }
    for label in &labels[..labels.len() - 1] {
        let chars: Vec<char> = label.chars().collect();
        if chars.is_empty()
            || !chars[0].is_ascii_alphanumeric()
            || !chars[chars.len() - 1].is_ascii_alphanumeric()
            || !chars
                .iter()
                .all(|ch| ch.is_ascii_alphanumeric() || *ch == '-')
        {
            return None;
        }
    }
    Some(value.clone())
}

fn near_recipient_value(value: &Value) -> Option<Value> {
    let text = value.as_str()?;
    if text.is_empty()
        || code_points(text) > 128
        || !text
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | ':' | '-'))
    {
        return None;
    }
    Some(value.clone())
}

fn near_amount_value(value: &Value) -> Option<Value> {
    let text = value.as_str()?;
    if code_points(text) > 80 {
        return None;
    }
    let mut parts = text.splitn(2, '.');
    let whole = parts.next().unwrap_or("");
    let fraction = parts.next();
    let whole_ok = whole == "0"
        || (!whole.is_empty()
            && whole.chars().next().map_or(false, |ch| ('1'..='9').contains(&ch))
            && whole.chars().all(|ch| ch.is_ascii_digit()));
    let fraction_ok = match fraction {
        None => true,
        Some(frac) => {
            !frac.is_empty()
                && !frac.contains('.')
                && frac.chars().all(|ch| ch.is_ascii_digit())
        }
    };
    if whole_ok && fraction_ok {
        Some(value.clone())
    } else {
        None
    }
}

fn https_url_value(value: &Value) -> Option<Value> {
    let checked = required_string(value, 2_048)?;
    let text = checked.as_str()?;
    let cleaned: String = text.chars().filter(|ch| !matches!(ch, '\t' | '\n' | '\r')).collect();
    let trimmed = cleaned.trim_matches(|ch: char| ch <= ' ');
    let lower = trimmed.to_ascii_lowercase();
    let rest = lower.strip_prefix("https:")?;
    let authority = rest
        .strip_prefix("//")
        .unwrap_or(rest)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or("");
    if host_port.is_empty() || host_port.contains(|ch: char| ch <= ' ') {
        return None;
    }
    let host = if let Some(stripped) = host_port.strip_prefix('[') {
        let end = stripped.find(']')?;
        if end == 0 {
            return None;
        }
        &stripped[..end]
    } else {
        match host_port.split_once(':') {
            Some((host, port)) => {
                if port.is_empty() || !port.chars().all(|ch| ch.is_ascii_digit()) {
                    return None;
                }
                host
            }
            None => host_port,
        }
    };
    if host.is_empty() {
        return None;
    }
    Some(checked)
}

fn tab_id_field(map: &Map<String, Value>, out: &mut Map<String, Value>) -> Option<()> {
    required_field(map, out, "tabId", |item| required_string(item, IDENTIFIER_MAX))
}

fn snapshot_field(map: &Map<String, Value>, out: &mut Map<String, Value>) -> Option<()> {
    optional_field(map, out, "snapshot", bool_value)
}

fn vault_contact_fields(map: &Map<String, Value>, out: &mut Map<String, Value>) -> Option<()> {
    optional_field(map, out, "fullName", vault_text_value)?;
    optional_field(map, out, "address", vault_text_value)?;
    optional_field(map, out, "address2", vault_text_value)?;
    optional_field(map, out, "city", vault_text_value)?;
    optional_field(map, out, "region", vault_text_value)?;
    optional_field(map, out, "postalCode", vault_text_value)?;
    optional_field(map, out, "country", country_value)?;
    optional_field(map, out, "phone", vault_text_value)?;
    optional_field(map, out, "email", vault_text_value)
}

fn type_fields(map: &Map<String, Value>, out: &mut Map<String, Value>) -> Option<()> {
    optional_field(map, out, "target", target_value)?;
    timeout_field(map, out)?;
    required_field(map, out, "text", |item| {
        plain_string(item, 0, BROWSER_ACTION_TEXT_MAX)
    })?;
    optional_field(map, out, "mode", |item| enum_string(item, &["replace", "append"]))?;
    optional_field(map, out, "submit", bool_value)
}

fn press_fields(map: &Map<String, Value>, out: &mut Map<String, Value>) -> Option<()> {
    required_field(map, out, "key", |item| required_string(item, 128))?;
    optional_field(map, out, "target", target_value)?;
    timeout_field(map, out)
}

fn scroll_fields(map: &Map<String, Value>, out: &mut Map<String, Value>) -> Option<()> {
    optional_field(map, out, "target", target_value)?;
    optional_field(map, out, "deltaX", |item| number_in(item, -100_000.0, 100_000.0))?;
    optional_field(map, out, "deltaY", |item| number_in(item, -100_000.0, 100_000.0))?;
    timeout_field(map, out)
}

fn wait_fields(map: &Map<String, Value>, out: &mut Map<String, Value>) -> Option<()> {
    optional_field(map, out, "target", target_value)?;
    optional_field(map, out, "text", |item| required_string(item, 2_000))?;
    optional_field(map, out, "url", |item| required_string(item, BROWSER_URL_MAX))?;
    optional_field(map, out, "state", |item| {
        enum_string(item, &["load", "domcontentloaded", "dom-quiet"])
    })?;
    timeout_field(map, out)
}

fn evaluate_fields(map: &Map<String, Value>, out: &mut Map<String, Value>) -> Option<()> {
    required_field(map, out, "expression", |item| {
        let text = item.as_str()?;
        let length = code_points(text);
        if !(1..=EXPRESSION_MAX).contains(&length) || js_trim(text).is_empty() {
            return None;
        }
        Some(item.clone())
    })?;
    optional_field(map, out, "awaitPromise", bool_value)?;
    timeout_field(map, out)
}

fn legacy_action_value(value: &Value) -> Option<Value> {
    let map = value.as_object()?;
    let kind = map.get("type")?.as_str()?;
    if !matches!(kind, "click" | "type" | "key" | "scroll" | "back" | "forward" | "reload") {
        return None;
    }
    let mut out = Map::new();
    out.insert("type".to_string(), Value::String(kind.to_string()));
    match kind {
        "click" => {
            required_field(map, &mut out, "ref", |item| required_string(item, IDENTIFIER_MAX))?;
        }
        "type" => {
            required_field(map, &mut out, "ref", |item| required_string(item, IDENTIFIER_MAX))?;
            required_field(map, &mut out, "text", |item| {
                required_string(item, BROWSER_ACTION_TEXT_MAX)
            })?;
        }
        "key" => {
            required_field(map, &mut out, "key", |item| required_string(item, 32))?;
        }
        "scroll" => {
            required_field(map, &mut out, "deltaY", |item| {
                let number = item.as_f64()?;
                if number.is_finite() {
                    Some(item.clone())
                } else {
                    None
                }
            })?;
        }
        _ => {}
    }
    if kind != "click" && kind != "type" {
        optional_field(map, &mut out, "ref", identifier_value)?;
    }
    if kind != "type" {
        optional_field(map, &mut out, "text", |item| {
            plain_string(item, 0, BROWSER_ACTION_TEXT_MAX)
        })?;
    }
    optional_field(map, &mut out, "submit", bool_value)?;
    if kind != "key" {
        optional_field(map, &mut out, "key", |item| plain_string(item, 0, 128))?;
    }
    if kind != "scroll" {
        optional_field(map, &mut out, "deltaY", |item| {
            let number = item.as_f64()?;
            if number.is_finite() {
                Some(item.clone())
            } else {
                None
            }
        })?;
    }
    Some(Value::Object(out))
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn parse_tool_call(tool: &str, value: &Value) -> Option<Value> {
    let map = value.as_object()?;
    let allowed: &[&str] = match tool {
        "open" => &["url", "browser"],
        "list_tabs" | "status" | "list_vault_items" => &[],
        "snapshot" => &["tabId", "image", "full"],
        "submit_secret" => &[
            "tabId", "method", "targets", "digits", "submission", "submitTarget", "loginId", "username",
        ],
        "list_logins" | "recording_start" | "recording_stop" | "close_tab" => &["tabId"],
        "save_vault_item" => &[
            "kind", "id", "label", "fullName", "address", "address2", "city", "region", "postalCode",
            "country", "phone", "email", "website", "username", "password", "twoStepKey", "nameOnCard",
            "expMonth", "expYear", "billingContactId",
        ],
        "request_vault_item" => &[
            "kind", "title", "label", "fullName", "address", "address2", "city", "region", "postalCode",
            "country", "phone", "email", "website", "username", "nameOnCard", "expMonth", "expYear",
        ],
        "delete_vault_item" => &["id"],
        "fill_card" => &["tabId", "cardId", "targets", "timeoutMs"],
        "request_link_payment" => &["amount", "currency", "merchantName", "merchantUrl", "context"],
        "request_near_payment" => &["domain", "recipient", "asset", "amount", "reason"],
        "request_takeover" => &["tabId", "reason"],
        "navigate" => &["tabId", "url", "direction", "timeoutMs"],
        "click" => &["tabId", "target", "timeoutMs", "button", "clickCount", "modifiers", "snapshot"],
        "type" => &["tabId", "target", "timeoutMs", "text", "mode", "submit", "snapshot"],
        "fill_fields" => &["tabId", "revision", "fields", "timeoutMs"],
        "press" => &["tabId", "key", "target", "timeoutMs", "snapshot"],
        "hover" => &["tabId", "target", "timeoutMs", "snapshot"],
        "scroll" => &["tabId", "target", "deltaX", "deltaY", "timeoutMs", "snapshot"],
        "select_option" => &["tabId", "target", "timeoutMs", "values", "snapshot"],
        "set_checked" => &["tabId", "target", "timeoutMs", "checked", "snapshot"],
        "drag" => &["tabId", "source", "target", "timeoutMs", "snapshot"],
        "upload_files" => &["tabId", "target", "timeoutMs", "snapshot", "paths"],
        "wait_for" => &["tabId", "target", "text", "url", "state", "timeoutMs"],
        "evaluate" => &["tabId", "expression", "awaitPromise", "timeoutMs"],
        "set_environment" => &[
            "tabId", "preset", "width", "height", "deviceScaleFactor", "colorScheme", "reducedMotion",
        ],
        "act" => &["tabId", "revision", "action"],
        "screenshot" => &["tabId", "ref", "save"],
        "run_script" => &["tabId", "script", "finalSnapshot", "timeoutMs"],
        "handle_dialog" => &["tabId", "dialogId", "accept"],
        _ => return None,
    };
    if map.keys().any(|key| !allowed.contains(&key.as_str())) {
        return None;
    }
    let mut out = Map::new();
    match tool {
        "open" => {
            required_field(map, &mut out, "url", |item| {
                required_string(item, BROWSER_URL_MAX)
            })?;
            optional_field(map, &mut out, "browser", |item| enum_string(item, &["chrome"]))?;
        }
        "list_tabs" | "status" | "list_vault_items" => {}
        "snapshot" => {
            tab_id_field(map, &mut out)?;
            optional_field(map, &mut out, "image", |item| {
                enum_string(item, &["auto", "always", "never"])
            })?;
            optional_field(map, &mut out, "full", bool_value)?;
        }
        "submit_secret" => {
            tab_id_field(map, &mut out)?;
            required_field(map, &mut out, "method", |item| {
                enum_string(item, &["password", "otp", "authenticator"])
            })?;
            required_field(map, &mut out, "targets", |item| {
                let items = item.as_array()?;
                if items.is_empty() || items.len() > 12 {
                    return None;
                }
                let mut targets = Vec::new();
                for entry in items {
                    targets.push(target_value(entry)?);
                }
                Some(Value::Array(targets))
            })?;
            match map.get("digits") {
                None => {
                    out.insert("digits".to_string(), Value::from(6));
                }
                Some(item) => {
                    let checked = int_in(item, 0.0, 12.0)?;
                    out.insert("digits".to_string(), checked);
                }
            }
            required_field(map, &mut out, "submission", |item| {
                enum_string(item, &["click", "enter", "on_input"])
            })?;
            optional_field(map, &mut out, "submitTarget", target_value)?;
            optional_field(map, &mut out, "loginId", |item| plain_string(item, 1, 520))?;
            optional_field(map, &mut out, "username", vault_text_value)?;
        }
        "list_logins" | "recording_start" | "recording_stop" | "close_tab" => {
            tab_id_field(map, &mut out)?;
        }
        "save_vault_item" => {
            required_field(map, &mut out, "kind", |item| {
                enum_string(item, &["contact", "login", "card"])
            })?;
            optional_field(map, &mut out, "id", identifier_value)?;
            optional_field(map, &mut out, "label", vault_text_value)?;
            vault_contact_fields(map, &mut out)?;
            optional_field(map, &mut out, "website", vault_text_value)?;
            optional_field(map, &mut out, "username", vault_text_value)?;
            optional_field(map, &mut out, "password", |item| plain_string(item, 0, 1024))?;
            optional_field(map, &mut out, "twoStepKey", |item| plain_string(item, 0, 1024))?;
            optional_field(map, &mut out, "nameOnCard", vault_text_value)?;
            optional_field(map, &mut out, "expMonth", |item| int_in(item, 1.0, 12.0))?;
            optional_field(map, &mut out, "expYear", |item| int_in(item, 2000.0, 2099.0))?;
            match map.get("billingContactId") {
                None => {}
                Some(Value::Null) => {
                    out.insert("billingContactId".to_string(), Value::Null);
                }
                Some(item) => {
                    let checked = identifier_value(item)?;
                    out.insert("billingContactId".to_string(), checked);
                }
            }
        }
        "request_vault_item" => {
            required_field(map, &mut out, "kind", |item| {
                enum_string(item, &["login", "card", "contact"])
            })?;
            required_field(map, &mut out, "title", |item| required_string(item, 200))?;
            optional_field(map, &mut out, "label", vault_text_value)?;
            vault_contact_fields(map, &mut out)?;
            optional_field(map, &mut out, "website", vault_text_value)?;
            optional_field(map, &mut out, "username", vault_text_value)?;
            optional_field(map, &mut out, "nameOnCard", vault_text_value)?;
            optional_field(map, &mut out, "expMonth", |item| int_in(item, 1.0, 12.0))?;
            optional_field(map, &mut out, "expYear", |item| int_in(item, 2000.0, 2099.0))?;
        }
        "delete_vault_item" => {
            required_field(map, &mut out, "id", identifier_value)?;
        }
        "fill_card" => {
            tab_id_field(map, &mut out)?;
            required_field(map, &mut out, "cardId", identifier_value)?;
            required_field(map, &mut out, "targets", |item| {
                let targets = item.as_object()?;
                if targets
                    .keys()
                    .any(|key| !["number", "securityCode", "expiry", "expMonth", "expYear", "nameOnCard"].contains(&key.as_str()))
                {
                    return None;
                }
                if targets.contains_key("expiry")
                    && (targets.contains_key("expMonth") || targets.contains_key("expYear"))
                {
                    return None;
                }
                let mut checked = Map::new();
                required_field(targets, &mut checked, "number", target_value)?;
                optional_field(targets, &mut checked, "securityCode", target_value)?;
                optional_field(targets, &mut checked, "expiry", target_value)?;
                optional_field(targets, &mut checked, "expMonth", target_value)?;
                optional_field(targets, &mut checked, "expYear", target_value)?;
                optional_field(targets, &mut checked, "nameOnCard", target_value)?;
                Some(Value::Object(checked))
            })?;
            timeout_field(map, &mut out)?;
        }
        "request_link_payment" => {
            required_field(map, &mut out, "amount", |item| int_in(item, 1.0, 100_000_000.0))?;
            optional_field(map, &mut out, "currency", |item| {
                let text = item.as_str()?;
                if text.len() == 3 && text.chars().all(|ch| ch.is_ascii_alphabetic()) {
                    Some(item.clone())
                } else {
                    None
                }
            })?;
            required_field(map, &mut out, "merchantName", |item| required_string(item, 200))?;
            required_field(map, &mut out, "merchantUrl", https_url_value)?;
            required_field(map, &mut out, "context", |item| trimmed_range_value(item, 100, 2_000))?;
        }
        "request_near_payment" => {
            required_field(map, &mut out, "domain", near_domain_value)?;
            required_field(map, &mut out, "recipient", near_recipient_value)?;
            required_field(map, &mut out, "asset", |item| required_string(item, 160))?;
            required_field(map, &mut out, "amount", near_amount_value)?;
            required_field(map, &mut out, "reason", |item| trimmed_range_value(item, 10, 500))?;
        }
        "request_takeover" => {
            tab_id_field(map, &mut out)?;
            optional_field(map, &mut out, "reason", |item| {
                enum_string(item, &["sign-in-blocked"])
            })?;
        }
        "navigate" => {
            tab_id_field(map, &mut out)?;
            navigate_fields(map, &mut out)?;
        }
        "click" => {
            tab_id_field(map, &mut out)?;
            click_fields(map, &mut out)?;
            snapshot_field(map, &mut out)?;
        }
        "type" => {
            tab_id_field(map, &mut out)?;
            type_fields(map, &mut out)?;
            snapshot_field(map, &mut out)?;
        }
        "fill_fields" => {
            tab_id_field(map, &mut out)?;
            required_field(map, &mut out, "revision", revision_value)?;
            required_field(map, &mut out, "fields", |item| {
                let items = item.as_array()?;
                if items.is_empty() || items.len() > 16 {
                    return None;
                }
                let mut refs = Vec::new();
                let mut bytes = 0usize;
                let mut checked = Vec::new();
                for entry in items {
                    let field = entry.as_object()?;
                    if field.keys().any(|key| !["ref", "text"].contains(&key.as_str())) {
                        return None;
                    }
                    let reference = field.get("ref")?;
                    identifier_value(reference)?;
                    refs.push(reference.as_str().unwrap_or("").to_string());
                    let text = field.get("text")?.as_str()?;
                    plain_string(&Value::String(text.to_string()), 0, 16_384)?;
                    bytes += text.len();
                    let mut clean = Map::new();
                    clean.insert("ref".to_string(), reference.clone());
                    clean.insert("text".to_string(), Value::String(text.to_string()));
                    checked.push(Value::Object(clean));
                }
                if bytes > 16_384
                    || refs
                        .iter()
                        .any(|candidate| refs.iter().filter(|other| *other == candidate).count() > 1)
                {
                    return None;
                }
                Some(Value::Array(checked))
            })?;
            optional_field(map, &mut out, "timeoutMs", |item| int_in(item, 1.0, 30_000.0))?;
        }
        "press" => {
            tab_id_field(map, &mut out)?;
            press_fields(map, &mut out)?;
            snapshot_field(map, &mut out)?;
        }
        "hover" => {
            tab_id_field(map, &mut out)?;
            hover_fields(map, &mut out)?;
            snapshot_field(map, &mut out)?;
        }
        "scroll" => {
            tab_id_field(map, &mut out)?;
            scroll_fields(map, &mut out)?;
            snapshot_field(map, &mut out)?;
        }
        "select_option" => {
            tab_id_field(map, &mut out)?;
            hover_fields(map, &mut out)?;
            required_field(map, &mut out, "values", select_values_value)?;
            snapshot_field(map, &mut out)?;
        }
        "set_checked" => {
            tab_id_field(map, &mut out)?;
            hover_fields(map, &mut out)?;
            required_field(map, &mut out, "checked", bool_value)?;
            snapshot_field(map, &mut out)?;
        }
        "drag" => {
            tab_id_field(map, &mut out)?;
            required_field(map, &mut out, "source", target_value)?;
            required_field(map, &mut out, "target", target_value)?;
            timeout_field(map, &mut out)?;
            snapshot_field(map, &mut out)?;
        }
        "upload_files" => {
            tab_id_field(map, &mut out)?;
            required_field(map, &mut out, "target", target_value)?;
            timeout_field(map, &mut out)?;
            snapshot_field(map, &mut out)?;
            required_field(map, &mut out, "paths", |item| {
                let items = item.as_array()?;
                if items.is_empty() || items.len() > 10 {
                    return None;
                }
                for entry in items {
                    plain_string(entry, 1, 4_096)?;
                }
                Some(item.clone())
            })?;
        }
        "wait_for" => {
            tab_id_field(map, &mut out)?;
            wait_fields(map, &mut out)?;
        }
        "evaluate" => {
            tab_id_field(map, &mut out)?;
            evaluate_fields(map, &mut out)?;
        }
        "set_environment" => {
            tab_id_field(map, &mut out)?;
            optional_field(map, &mut out, "preset", |item| {
                enum_string(item, &["fill", "desktop", "tablet", "mobile", "custom"])
            })?;
            optional_field(map, &mut out, "width", |item| int_in(item, 320.0, 16_384.0))?;
            optional_field(map, &mut out, "height", |item| int_in(item, 240.0, 16_384.0))?;
            optional_field(map, &mut out, "deviceScaleFactor", |item| {
                number_in(item, 0.5, 4.0)
            })?;
            optional_field(map, &mut out, "colorScheme", |item| {
                enum_string(item, &["light", "dark", "system"])
            })?;
            optional_field(map, &mut out, "reducedMotion", bool_value)?;
        }
        "act" => {
            tab_id_field(map, &mut out)?;
            required_field(map, &mut out, "revision", revision_value)?;
            required_field(map, &mut out, "action", legacy_action_value)?;
        }
        "screenshot" => {
            tab_id_field(map, &mut out)?;
            optional_field(map, &mut out, "ref", identifier_value)?;
            optional_field(map, &mut out, "save", bool_value)?;
        }
        "run_script" => {
            tab_id_field(map, &mut out)?;
            required_field(map, &mut out, "script", |item| required_string(item, 20_000))?;
            optional_field(map, &mut out, "finalSnapshot", bool_value)?;
            optional_field(map, &mut out, "timeoutMs", |item| {
                int_in(item, 1_000.0, 120_000.0)
            })?;
        }
        "handle_dialog" => {
            tab_id_field(map, &mut out)?;
            required_field(map, &mut out, "dialogId", identifier_value)?;
            required_field(map, &mut out, "accept", bool_value)?;
        }
        _ => {
            required_field(map, &mut out, "url", |item| {
                required_string(item, BROWSER_URL_MAX)
            })?;
            optional_field(map, &mut out, "browser", |item| enum_string(item, &["chrome"]))?;
        }
    }
    Some(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "parseStep" => {
            let step = request.get("step").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                parse_step(step).unwrap_or(Value::Null),
            );
            Ok(Value::Object(result))
        }
        "parseToolCall" => {
            let tool = field_str(&request, "tool").ok_or_else(|| "invalidRequest".to_string())?;
            let args = request.get("args").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                parse_tool_call(tool, args).unwrap_or(Value::Null),
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_step_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_step_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
