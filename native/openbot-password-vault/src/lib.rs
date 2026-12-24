use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

struct ResolvedSite {
    protocol: String,
    host: String,
    hostname: String,
    domain: Option<String>,
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn parse_site(value: &Value) -> Option<Option<ResolvedSite>> {
    match value {
        Value::Null => Some(None),
        Value::Object(record) => {
            let domain = match record.get("domain") {
                Some(Value::Null) | None => None,
                Some(Value::String(text)) => Some(text.clone()),
                _ => return None,
            };
            Some(Some(ResolvedSite {
                protocol: record.get("protocol").and_then(Value::as_str)?.to_string(),
                host: record.get("host").and_then(Value::as_str)?.to_string(),
                hostname: record.get("hostname").and_then(Value::as_str)?.to_string(),
                domain,
            }))
        }
        _ => None,
    }
}

fn matches_origin(autofill: &str, page: Option<&ResolvedSite>, saved: Option<&ResolvedSite>) -> bool {
    if autofill == "never" {
        return false;
    }
    let (Some(page), Some(saved)) = (page, saved) else {
        return false;
    };
    if saved.protocol != "http:" && saved.protocol != "https:" {
        return false;
    }
    if page.protocol == "http:" {
        return saved.protocol == "http:" && page.host == saved.host;
    }
    if page.protocol != "https:" {
        return false;
    }
    if saved.protocol == "http:" {
        return page.hostname == saved.hostname;
    }
    if autofill == "exact" {
        return page.host == saved.host;
    }
    if page.hostname == saved.hostname {
        return true;
    }
    match (&page.domain, &saved.domain) {
        (Some(page_domain), Some(saved_domain)) => page_domain == saved_domain,
        _ => false,
    }
}

fn vault_closed_text(status: Option<&str>) -> &'static str {
    match status {
        Some("unavailable") => {
            "The Vault is closed, because the secret storage of this computer did not answer. Tell the user to open Server settings > Vault, which shows what to do."
        }
        Some("unreadable") => {
            "The Vault is closed, because OpenBot cannot decrypt the Vault file on this computer. Tell the user to open Server settings > Vault, which shows what to do. Only the user decides to reset the Vault, because a reset deletes all its items."
        }
        _ => "No Vault is available on this computer. Ask the user.",
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "matchesOrigin" => {
            let autofill = field_str(&request, "autofill").ok_or_else(|| "invalidRequest".to_string())?;
            let page_raw = request.get("page").ok_or_else(|| "invalidRequest".to_string())?;
            let saved_raw = request.get("saved").ok_or_else(|| "invalidRequest".to_string())?;
            let page = parse_site(page_raw).ok_or_else(|| "invalidRequest".to_string())?;
            let saved = parse_site(saved_raw).ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "matches".to_string(),
                Value::Bool(matches_origin(autofill, page.as_ref(), saved.as_ref())),
            );
            Ok(Value::Object(result))
        }
        "vaultClosedText" => {
            let status = match request.get("status") {
                Some(Value::Null) | None => None,
                Some(Value::String(item)) => Some(item.as_str()),
                Some(_) => return Err("invalidRequest".to_string()),
            };
            let mut result = Map::new();
            result.insert("text".to_string(), Value::String(vault_closed_text(status).to_string()));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_password_vault_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_password_vault_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
