use crate::js_text::js_trim;
use serde_json::{Map, Number, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

const OAUTH_KEYS: [&str; 7] = [
    "code",
    "state",
    "access_token",
    "id_token",
    "refresh_token",
    "oauth_token",
    "oauth_verifier",
];

const SESSION_COOKIE_LIFETIME_SECONDS: i64 = 30 * 24 * 60 * 60;

fn keep_pairs(pairs: &[Value]) -> Option<Vec<Value>> {
    let mut kept = Vec::new();
    for pair in pairs {
        let items = pair.as_array()?;
        if items.len() != 2 {
            return None;
        }
        let key = items[0].as_str()?;
        let text = items[1].as_str()?;
        if OAUTH_KEYS.contains(&key) {
            continue;
        }
        kept.push(Value::Array(vec![
            Value::String(key.to_string()),
            Value::String(text.to_string()),
        ]));
    }
    Some(kept)
}

fn popup_scrub(search: &[Value], fragment: &[Value]) -> Option<Value> {
    let kept_search = keep_pairs(search)?;
    let kept_fragment = keep_pairs(fragment)?;
    let changed = kept_fragment.len() != fragment.len();
    let mut out = Map::new();
    out.insert("search".to_string(), Value::Array(kept_search));
    out.insert("fragment".to_string(), Value::Array(kept_fragment));
    out.insert("changed".to_string(), Value::Bool(changed));
    Some(Value::Object(out))
}

fn public_notes(state: Option<&Value>, secret: bool) -> Option<Value> {
    if secret {
        return Some(Value::Null);
    }
    let Some(state) = state.filter(|value| !value.is_null()) else {
        return Some(Value::Null);
    };
    let picking = state.get("picking")?.as_bool()?;
    let notes = state.get("notes")?.clone();
    let items = notes.as_array()?;
    if !picking && items.is_empty() {
        return Some(Value::Null);
    }
    let mut out = Map::new();
    out.insert("picking".to_string(), Value::Bool(picking));
    out.insert("notes".to_string(), notes);
    Some(Value::Object(out))
}

fn restored_title(pending: bool, sleeping: Option<&str>, hostname: Option<&str>) -> Option<String> {
    if !pending {
        return None;
    }
    if let Some(title) = sleeping.filter(|value| !value.is_empty()) {
        return Some(title.to_string());
    }
    hostname
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn has_expiry(attributes: &[&str]) -> bool {
    attributes.iter().any(|attribute| {
        let name = attribute.split('=').next().unwrap_or("");
        let lowered = js_trim(name).to_ascii_lowercase();
        lowered == "expires" || lowered == "max-age"
    })
}

fn clears_value(pair: &str) -> bool {
    match pair.find('=') {
        Some(separator) => js_trim(&pair[separator + 1..]).is_empty(),
        None => false,
    }
}

fn with_max_age(set_cookie: &str) -> String {
    let mut parts = set_cookie.split(';');
    let pair = parts.next().unwrap_or("");
    let attributes: Vec<&str> = parts.collect();
    if has_expiry(&attributes) || clears_value(pair) {
        set_cookie.to_string()
    } else {
        format!("{set_cookie}; Max-Age={SESSION_COOKIE_LIFETIME_SECONDS}")
    }
}

fn rewrite_cookie_headers(headers: Option<&Value>) -> Option<Value> {
    let map = match headers {
        Some(Value::Null) | None => return Some(Value::Null),
        Some(Value::Object(map)) => map,
        _ => return None,
    };
    let mut changed = false;
    let mut kept = Map::new();
    for (name, values) in map {
        let items = values.as_array()?;
        let mut texts = Vec::with_capacity(items.len());
        for item in items {
            texts.push(item.as_str()?);
        }
        if !name.eq_ignore_ascii_case("set-cookie") {
            kept.insert(name.clone(), values.clone());
            continue;
        }
        let rewritten: Vec<String> = texts.iter().map(|text| with_max_age(text)).collect();
        if rewritten.iter().zip(texts.iter()).any(|(next, prior)| next != prior) {
            changed = true;
        }
        kept.insert(
            name.clone(),
            Value::Array(rewritten.into_iter().map(Value::String).collect()),
        );
    }
    Some(if changed { Value::Object(kept) } else { Value::Null })
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    let mut result = Map::new();
    match op {
        "isXOnboardingLanding" => {
            let hostname = record.get("hostname")?.as_str()?;
            let pathname = record.get("pathname")?.as_str()?;
            let matched = (hostname == "x.com" || hostname == "www.x.com") && pathname == "/i/jf/onboarding/web";
            result.insert("value".to_string(), Value::Bool(matched));
        }
        "popupScrub" | "popupScrubAll" => {
            let search = record.get("search")?.as_array()?;
            let fragment = record.get("fragment")?.as_array()?;
            result.insert("value".to_string(), popup_scrub(search, fragment)?);
        }
        "isPersistableDecision" => {
            let protocol = record.get("protocol").and_then(Value::as_str);
            result.insert(
                "value".to_string(),
                Value::Bool(matches!(protocol, Some("http:" | "https:"))),
            );
        }
        "publicElementNotesState" => {
            let secret = record.get("secret").and_then(Value::as_bool).unwrap_or(false);
            result.insert("value".to_string(), public_notes(record.get("state"), secret)?);
        }
        "restoredTitle" => {
            let pending = record.get("pending").and_then(Value::as_bool).unwrap_or(false);
            let sleeping = record.get("sleepingTitle").and_then(Value::as_str);
            let hostname = record.get("hostname").and_then(Value::as_str);
            let title = restored_title(pending, sleeping, hostname);
            result.insert("value".to_string(), title.map_or(Value::Null, Value::String));
        }
        "currentTabUrl" => {
            let current = record.get("currentUrl")?.as_str()?;
            let requested = record.get("requestedUrl")?.as_str()?;
            let persistable = record.get("persistable").and_then(Value::as_bool).unwrap_or(false);
            result.insert(
                "value".to_string(),
                Value::String(if persistable { current } else { requested }.to_string()),
            );
        }
        "hasHistoryEntry" => {
            let can_go = record.get("canGo").and_then(Value::as_bool).unwrap_or(false);
            let url = record.get("url").and_then(Value::as_str).unwrap_or("");
            result.insert("value".to_string(), Value::Bool(can_go && !url.is_empty()));
        }
        "tabTitle" => {
            let secret = record.get("secret").and_then(Value::as_bool).unwrap_or(false);
            let restored = record.get("restored").and_then(Value::as_str);
            let scrubbed = record.get("scrubbed").and_then(Value::as_str).unwrap_or("");
            let title = if secret {
                "Secure authentication"
            } else if let Some(text) = restored.filter(|value| !value.is_empty()) {
                text
            } else if !scrubbed.is_empty() {
                scrubbed
            } else {
                "New tab"
            };
            result.insert("value".to_string(), Value::String(title.to_string()));
        }
        "elementNotesCount" => {
            let notes = record.get("notes")?.as_array()?;
            result.insert("value".to_string(), Value::from(notes.len() as i64));
        }
        "cookieExpiration" => {
            let now_ms = record.get("nowMs")?.as_f64()?;
            let value = (now_ms / 1000.0).floor() + SESSION_COOKIE_LIFETIME_SECONDS as f64;
            if !value.is_finite() {
                return None;
            }
            result.insert(
                "value".to_string(),
                Number::from_f64(value).map_or(Value::Null, Value::Number),
            );
        }
        "cookieHeaders" => {
            result.insert("value".to_string(), rewrite_cookie_headers(record.get("headers"))?);
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_browser_helpers_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubs_oauth_params_and_rewrites_session_cookies() {
        let scrubbed = dispatch(&serde_json::json!({
            "op": "popupScrub",
            "search": [["code", "secret"], ["q", "café"]],
            "fragment": [["access_token", "tok"], ["tab", "1"]]
        }))
        .unwrap();
        assert_eq!(scrubbed["value"]["search"], serde_json::json!([["q", "café"]]));
        assert_eq!(scrubbed["value"]["fragment"], serde_json::json!([["tab", "1"]]));
        assert_eq!(scrubbed["value"]["changed"], true);

        let headers = dispatch(&serde_json::json!({
            "op": "cookieHeaders",
            "headers": {
                "Set-Cookie": ["sid=abc; HttpOnly", "old=; Path=/"]
            }
        }))
        .unwrap();
        let arr = headers["value"]["Set-Cookie"].as_array().unwrap();
        assert!(arr[0].as_str().unwrap().contains("Max-Age=2592000"));
        assert_eq!(arr[1], "old=; Path=/");
    }

    #[test]
    fn resolves_tab_title_and_public_element_notes() {
        let title = dispatch(&serde_json::json!({
            "op": "tabTitle",
            "secret": false,
            "restored": "Página Ñ",
            "scrubbed": "fallback"
        }))
        .unwrap();
        assert_eq!(title["value"], "Página Ñ");

        let hidden = dispatch(&serde_json::json!({
            "op": "publicElementNotesState",
            "state": { "picking": false, "notes": [] },
            "secret": false
        }))
        .unwrap();
        assert_eq!(hidden["value"], Value::Null);
    }
}
