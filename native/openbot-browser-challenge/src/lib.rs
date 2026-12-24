use serde_json::{Map, Number, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_num(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn object_or_null_result(value: Option<Map<String, Value>>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::Object));
    Ok(Value::Object(result))
}

fn read_checkbox(value: Option<&Value>) -> Option<Map<String, Value>> {
    let record = value.and_then(Value::as_object)?;
    let x = record.get("x").and_then(Value::as_f64)?;
    let y = record.get("y").and_then(Value::as_f64)?;
    if x >= 0.0 && y >= 0.0 {
        let mut out = Map::new();
        out.insert("x".to_string(), Number::from_f64(x).map_or(Value::Null, Value::Number));
        out.insert("y".to_string(), Number::from_f64(y).map_or(Value::Null, Value::Number));
        Some(out)
    } else {
        None
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "readChallenge" => {
            let Some(record) = request.get("value").and_then(Value::as_object) else {
                return object_or_null_result(None);
            };
            let kind = record.get("kind").and_then(Value::as_str);
            if !matches!(kind, Some("non-interactive") | Some("interactive") | Some("block")) {
                return object_or_null_result(None);
            }
            let (Some(vendor), Some(signal)) = (
                record.get("vendor").and_then(Value::as_str),
                record.get("signal").and_then(Value::as_str),
            ) else {
                return object_or_null_result(None);
            };
            let mut out = Map::new();
            out.insert("vendor".to_string(), Value::String(vendor.to_string()));
            out.insert("kind".to_string(), Value::String(kind.unwrap_or_default().to_string()));
            out.insert("signal".to_string(), Value::String(signal.to_string()));
            out.insert(
                "checkbox".to_string(),
                read_checkbox(record.get("checkbox")).map_or(Value::Null, Value::Object),
            );
            out.insert(
                "puzzle".to_string(),
                Value::Bool(record.get("puzzle") == Some(&Value::Bool(true))),
            );
            object_or_null_result(Some(out))
        }
        "widgetCheckbox" => {
            let left = field_num(&request, "left").ok_or_else(invalid)?;
            let top = field_num(&request, "top").ok_or_else(invalid)?;
            let width = field_num(&request, "width").ok_or_else(invalid)?;
            let height = field_num(&request, "height").ok_or_else(invalid)?;
            let viewport_width = field_num(&request, "viewportWidth");
            let viewport_height = field_num(&request, "viewportHeight");
            let inside = viewport_width.is_some_and(|candidate| candidate.is_finite())
                && viewport_height.is_some_and(|candidate| candidate.is_finite())
                && (200.0..=420.0).contains(&width)
                && (50.0..=100.0).contains(&height)
                && left >= 0.0
                && top >= 0.0
                && left + width <= viewport_width.unwrap_or(f64::NAN)
                && top + height <= viewport_height.unwrap_or(f64::NAN);
            if !inside {
                return object_or_null_result(None);
            }
            let mut out = Map::new();
            out.insert(
                "x".to_string(),
                Number::from_f64((left + 28.0).round()).map_or(Value::Null, Value::Number),
            );
            out.insert(
                "y".to_string(),
                Number::from_f64((top + height / 2.0).round()).map_or(Value::Null, Value::Number),
            );
            object_or_null_result(Some(out))
        }
        "describeChallenge" => {
            let detected = request.get("detected").and_then(Value::as_object);
            let waited_ms = request.get("waitedMs").cloned().ok_or_else(invalid)?;
            let vendor_of = |record: &Map<String, Value>| {
                record.get("vendor").and_then(Value::as_str).map(str::to_string)
            };
            let build = |vendor: String, status: &str, next: String, target: Option<Map<String, Value>>| {
                let mut out = Map::new();
                out.insert("vendor".to_string(), Value::String(vendor));
                out.insert("status".to_string(), Value::String(status.to_string()));
                out.insert("waitedMs".to_string(), waited_ms.clone());
                if let Some(target) = target {
                    out.insert("target".to_string(), Value::Object(target));
                }
                out.insert("next".to_string(), Value::String(next));
                Ok::<Value, String>(Value::Object(out))
            };
            if let Some(record) = detected
                && record.get("kind").and_then(Value::as_str) == Some("block")
            {
                let Some(vendor) = vendor_of(record) else {
                    return Err(invalid());
                };
                return build(
                    vendor,
                    "blocked",
                    "The site's bot protection refuses this browser. Do not reload or retry; report it to the user.".to_string(),
                    None,
                );
            }
            if let Some(record) = detected
                && record.get("kind").and_then(Value::as_str) == Some("non-interactive")
                && field_bool(&request, "checking").unwrap_or(false)
            {
                let Some(vendor) = vendor_of(record) else {
                    return Err(invalid());
                };
                return build(
                    vendor,
                    "checking",
                    "The security check is still running. Do not reload or click it; call snapshot, which waits for it.".to_string(),
                    None,
                );
            }
            if detected.is_some() && field_bool(&request, "afterTakeover").unwrap_or(false) {
                let Some(vendor) = detected.and_then(vendor_of) else {
                    return Err(invalid());
                };
                return build(
                    vendor,
                    "blocked",
                    "The user took over this tab, and the security check is still here: the site refuses this browser, often because of its network address. Do not reload, retry, or call request_takeover for it again unless the user asks. In one plain sentence, tell the user that the site blocks this browser.".to_string(),
                    None,
                );
            }
            let click_once = request.get("clickOnce").and_then(Value::as_object);
            if detected.is_some() && click_once.is_some() {
                let record = detected.ok_or_else(invalid)?;
                let Some(vendor) = vendor_of(record) else {
                    return Err(invalid());
                };
                let click = click_once.ok_or_else(invalid)?;
                let mut target = Map::new();
                target.insert("kind".to_string(), Value::String("point".to_string()));
                target.insert("x".to_string(), click.get("x").cloned().ok_or_else(invalid)?);
                target.insert("y".to_string(), click.get("y").cloned().ok_or_else(invalid)?);
                return build(
                    vendor,
                    "click-once",
                    "This check can pass with one click on its checkbox. Call click with target, then call snapshot, which waits for the check. Click it only once, and do not reload or solve a puzzle. If the check stays, call request_takeover so the user solves it; in a routine run, report it.".to_string(),
                    Some(target),
                );
            }
            if let Some(record) = detected {
                let Some(vendor) = vendor_of(record) else {
                    return Err(invalid());
                };
                let next = field_str(&request, "needsUserNext").ok_or_else(invalid)?;
                return build(vendor, "needs-user", next.to_string(), None);
            }
            if let Some(cleared) = field_str(&request, "clearedVendor") {
                return build(
                    cleared.to_string(),
                    "cleared",
                    "The security check passed while OpenBot waited. Continue with this snapshot.".to_string(),
                    None,
                );
            }
            object_or_null_result(None)
        }
        "httpSignIn" => {
            let next = field_str(&request, "nextText").ok_or_else(invalid)?;
            let mut out = Map::new();
            out.insert("vendor".to_string(), Value::String("http-sign-in".to_string()));
            out.insert("status".to_string(), Value::String("needs-user".to_string()));
            out.insert("waitedMs".to_string(), Value::from(0));
            out.insert("next".to_string(), Value::String(next.to_string()));
            Ok(Value::Object(out))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_challenge_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_challenge_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
