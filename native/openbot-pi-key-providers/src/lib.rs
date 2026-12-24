use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn read_key_source(provider: &str, variable: &str) -> String {
    format!(
        r##"
  const slot = Symbol.for("openbot.pi.{provider}ApiKey");
  globalThis[slot] ??= process.env.{variable};
  delete process.env.{variable};
  const key = globalThis[slot];
  if (!key) return;
  const literal = key.replaceAll("$", "$$$$");
  const apiKey = literal.replace(/^!/, "$$!");"##,
        provider = provider,
        variable = variable
    )
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "readKeySource" => {
            let provider = field_str(&request, "provider").ok_or_else(|| "invalidRequest".to_string())?;
            let variable = field_str(&request, "variable").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(read_key_source(provider, variable))
        }
        "keyExtensionVariable" => {
            let provider = field_str(&request, "provider").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), key_extension_variable(provider));
            Ok(Value::Object(result))
        }
        "extensionFileName" => {
            let provider = field_str(&request, "provider").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(format!("{provider}.mjs"))
        }
        "extensionFolderPrefix" => string_result("openbot-pi-".to_string()),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_pi_key_providers_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_pi_key_providers_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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

fn key_extension_variable(provider: &str) -> Value {
    let variable = match provider {
        "inception" => "OPENBOT_PI_INCEPTION_API_KEY",
        "deepseek" => "OPENBOT_PI_DEEPSEEK_API_KEY",
        "openrouter" => "OPENBOT_PI_OPENROUTER_API_KEY",
        _ => return Value::Null,
    };
    let mut out = Map::new();
    out.insert("variable".to_string(), Value::String(variable.to_string()));
    Value::Object(out)
}
