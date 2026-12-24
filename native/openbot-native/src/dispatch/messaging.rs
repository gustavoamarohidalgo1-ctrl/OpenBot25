use serde_json::value::RawValue;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

const SCAN_IN_JS: &CStr = c"";

fn reply(line: &str) -> Option<CString> {
    let fields: HashMap<String, &RawValue> = match serde_json::from_str(line) {
        Ok(fields) => fields,
        Err(_) if line.contains("\\u") => return Some(SCAN_IN_JS.to_owned()),
        Err(_) => return None,
    };
    if fields.get("id")?.get().parse::<f64>().ok()? != 1.0 {
        return None;
    }
    let key = if fields.contains_key("error") {
        "error"
    } else {
        "result"
    };
    let value = fields.get(key)?.get();
    CString::new(format!(r#"{{"{key}":{value}}}"#)).ok()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_messaging_reply_v1(output: *const c_char) -> *mut c_char {
    if output.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(output) }.to_str().ok()?;
        text.lines().find_map(reply)
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}
