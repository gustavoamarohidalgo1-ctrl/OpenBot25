use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn refused_kind(input: &Map<String, Value>) -> Value {
    let flag = |key: &str| input.get(key).and_then(Value::as_bool) == Some(true);
    let provider = input.get("provider").and_then(Value::as_str).unwrap_or("");
    let code: &str = if flag("foreign") {
        "foreignReasoning"
    } else if flag("blankHistory") {
        "blankHistoryText"
    } else if flag("codexUnstored") {
        "codexHistoryItemMissing"
    } else if flag("codexBare") {
        "codexRequestRefused"
    } else if flag("codexAudio") {
        "codexAudioRefused"
    } else if flag("imageTooSmall") {
        "imageTooSmall"
    } else if flag("imageTooLarge") {
        "imageTooLarge"
    } else if flag("imageCount") {
        if flag("imageLimitRepeated") {
            "imageCountRepeated"
        } else {
            "imageCount"
        }
    } else if flag("imageUnreadable") {
        "imageUnreadable"
    } else if flag("bodyLimit") {
        "requestTooLarge"
    } else if provider == "opencode" && flag("opencodeUnreadable") {
        "opencodeUnreadableContent"
    } else if flag("turnLimit") {
        "sessionTurnLimit"
    } else if flag("rejectedOpenCode") {
        "opencodeSessionRejected"
    } else if flag("refusedOpenCodeInput") {
        "opencodeInputRefused"
    } else if flag("rejectedAntigravity") {
        "antigravitySessionRejected"
    } else if flag("antigravityHistory") {
        "antigravityHistoryUnreadable"
    } else if flag("stuckAcp") {
        "acpTurnStuck"
    } else if flag("failedCompaction") {
        "openCodeCompactionFailure"
    } else if flag("museMcp") {
        "museMcpStartupFault"
    } else if flag("missingClaude") {
        "claudeSessionMissing"
    } else if flag("missingOpenCode") {
        "opencodeSessionMissing"
    } else if flag("claudeOverflow") {
        "claudeContextFull"
    } else if flag("piOverflow") {
        "requestTooLarge"
    } else {
        "none"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    Value::Object(out)
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "refusedKindAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(refused_kind(input))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_refused_kind_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_refused_kind_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
