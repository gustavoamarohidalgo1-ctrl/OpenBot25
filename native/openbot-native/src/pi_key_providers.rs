use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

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

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_pi_key_providers_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn resolves_pi_key_provider_helpers() {
        let ext = run(json!({ "op": "extensionFileName", "provider": "openai" })).expect("extensionFileName");
        assert!(ext.get("value").is_some());
    }
}
