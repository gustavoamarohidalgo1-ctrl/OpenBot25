use serde_json::{Map, Value};

use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}


fn is_untrusted(code: &str) -> bool {
    matches!(
        code,
        "SELF_SIGNED_CERT_IN_CHAIN"
            | "DEPTH_ZERO_SELF_SIGNED_CERT"
            | "UNABLE_TO_GET_ISSUER_CERT"
            | "UNABLE_TO_GET_ISSUER_CERT_LOCALLY"
            | "UNABLE_TO_VERIFY_LEAF_SIGNATURE"
            | "CERT_UNTRUSTED"
            | "ERR_CERT_AUTHORITY_INVALID"
    )
}

fn is_name_mismatch(code: &str) -> bool {
    matches!(code, "ERR_TLS_CERT_ALTNAME_INVALID" | "ERR_CERT_COMMON_NAME_INVALID")
}



fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "isUntrusted" => {
            let code = field_str(&request, "code").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_untrusted(code))
        }
        "isNameMismatch" => {
            let code = field_str(&request, "code").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_name_mismatch(code))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_tls_certificate_errors_v1(input: *const c_char) -> *mut c_char {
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
    fn classifies_tls_certificate_error_codes() {
        let untrusted = run(json!({
            "op": "isUntrusted",
            "code": "DEPTH_ZERO_SELF_SIGNED_CERT"
        }))
        .expect("untrusted");
        assert_eq!(untrusted["value"], true);

        let mismatch = run(json!({
            "op": "isNameMismatch",
            "code": "ERR_TLS_CERT_ALTNAME_INVALID"
        }))
        .expect("mismatch");
        assert_eq!(mismatch["value"], true);
    }
}
