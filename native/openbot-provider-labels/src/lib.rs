use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn display_name(provider: &str) -> Option<&'static str> {
    let name = match provider {
        "codex" => "ChatGPT",
        "claude" => "Claude",
        "grok" => "Grok",
        "opencode" => "OpenCode",
        "antigravity" => "Gemini",
        "cursor" => "Cursor",
        "cline" => "Cline",
        "kimi" => "Kimi",
        "devin" => "Devin",
        "copilot" => "GitHub Copilot",
        "mistral" => "Mistral",
        "pi" => "Pi",
        "muse" => "Muse",
        "inception" => "Inception",
        "deepseek" => "DeepSeek",
        "openrouter" => "OpenRouter",
        "hermes" => "Hermes",
        "acp" => "Custom agent",
        _ => return None,
    };
    Some(name)
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "providerLabelOf" => {
            let provider = request
                .get("provider")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            match display_name(provider) {
                Some(name) => string_result(name.to_string()),
                None => Err("invalidRequest".to_string()),
            }
        }
        "providerForAgentOf" => {
            let provider = request
                .get("provider")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            if display_name(provider).is_none() {
                return Err("invalidRequest".to_string());
            }
            string_result(provider.to_string())
        }
        "providerCliNameOf" => {
            let provider = request
                .get("provider")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            match cli_name(provider) {
                Some(name) => string_result(name.to_string()),
                None => Err("invalidRequest".to_string()),
            }
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn cli_name(provider: &str) -> Option<&'static str> {
    let name = match provider {
        "codex" => "Codex CLI",
        "claude" => "Claude Code",
        "grok" => "Grok CLI",
        "opencode" => "OpenCode CLI",
        "antigravity" => "Antigravity CLI",
        "cursor" => "Cursor CLI",
        "cline" => "Cline CLI",
        "kimi" => "Kimi Code CLI",
        "devin" => "Devin CLI",
        "copilot" => "GitHub Copilot CLI",
        "mistral" => "Mistral Vibe",
        "pi" => "Pi CLI",
        "muse" => "Muse CLI",
        "inception" => "Pi CLI",
        "deepseek" => "Pi CLI",
        "openrouter" => "Pi CLI",
        "hermes" => "Hermes Agent",
        "acp" => "ACP agent",
        _ => return None,
    };
    Some(name)
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_labels_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_labels_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
