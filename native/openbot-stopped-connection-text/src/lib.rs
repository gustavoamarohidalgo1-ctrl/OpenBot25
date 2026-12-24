use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_opt_str<'a>(value: &'a Value, key: &str) -> Option<Option<&'a str>> {
    match value.get(key) {
        Some(Value::Null) => Some(None),
        Some(other) => other.as_str().map(Some),
        None => None,
    }
}

fn stopped_text(name: &str, kind: &str, relinked: Option<&str>) -> String {
    let apps = format!("Marketplace > Apps > {name}");
    match kind {
        "keys" => format!(
            "This connection does not run: OpenBot cannot read its saved keys. Tell the user to connect {name} again in {apps}.",
            name = name,
            apps = apps
        ),
        "access" => format!(
            "This connection does not run: {name} no longer accepts OpenBot here, because the app or bot was removed or its access ended. Tell the user to connect it again in {apps}.",
            name = name,
            apps = apps
        ),
        "moved" => {
            if let Some(relinked) = relinked.filter(|id| !id.is_empty()) {
                format!(
                    "This Telegram group became a supergroup and got a new id, so this link does not run. The group is linked again as connection {relinked}: use that connection.",
                    relinked = relinked
                )
            } else {
                format!(
                    "This Telegram group became a supergroup and got a new id, so this link does not run. The bot is still in the group. Tell the user to link the group again in {apps} > Link a chat.",
                    apps = apps
                )
            }
        }
        _ => format!(
            "This Telegram chat link does not run: the bot was removed from the chat, or the group became a supergroup and got a new id. Tell the user to check that the bot is in the chat, then link the chat again in {apps} > Link a chat.",
            apps = apps
        ),
    }
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "stoppedText" => {
            let name = field_str(&request, "name").ok_or_else(|| "invalidRequest".to_string())?;
            let kind = field_str(&request, "kind").ok_or_else(|| "invalidRequest".to_string())?;
            let relinked = field_opt_str(&request, "relinkedAs")
                .ok_or_else(|| "invalidRequest".to_string())?;
            string_result(stopped_text(name, kind, relinked))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_stopped_connection_text_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_stopped_connection_text_next(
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
