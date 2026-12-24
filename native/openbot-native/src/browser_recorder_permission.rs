use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

const RECORDER_ORIGIN_WITH_SLASH: &str = "https://recorder.openbot.invalid/";

fn handle(request: &Value) -> Option<Value> {
    if request.get("op")?.as_str()? != "isRecorderCapture" {
        return None;
    }
    let permission = request.get("permission").and_then(Value::as_str);
    let security_origin = request.get("securityOrigin").and_then(Value::as_str);
    let capture_starting = request.get("captureStarting")?.as_bool()?;
    let media_types: Option<Vec<&str>> = match request.get("mediaTypes") {
        Some(Value::Array(items)) => items
            .iter()
            .map(Value::as_str)
            .collect::<Option<Vec<_>>>(),
        _ => None,
    };
    let allowed = capture_starting
        && permission == Some("display-capture")
        && security_origin == Some(RECORDER_ORIGIN_WITH_SLASH)
        && media_types.as_deref() == Some(&["video"]);
    Some(json!({ "result": allowed }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_browser_recorder_permission_v1(
    input: *const c_char,
) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_only_starting_video_display_capture_from_recorder_origin() {
        let ok = handle(&json!({
            "op": "isRecorderCapture",
            "permission": "display-capture",
            "securityOrigin": "https://recorder.openbot.invalid/",
            "mediaTypes": ["video"],
            "captureStarting": true
        }))
        .unwrap();
        assert_eq!(ok["result"], true);

        let wrong_media = handle(&json!({
            "op": "isRecorderCapture",
            "permission": "display-capture",
            "securityOrigin": "https://recorder.openbot.invalid/",
            "mediaTypes": ["video", "audio"],
            "captureStarting": true
        }))
        .unwrap();
        assert_eq!(wrong_media["result"], false);

        let not_starting = handle(&json!({
            "op": "isRecorderCapture",
            "permission": "display-capture",
            "securityOrigin": "https://recorder.openbot.invalid/",
            "mediaTypes": ["video"],
            "captureStarting": false
        }))
        .unwrap();
        assert_eq!(not_starting["result"], false);
    }
}
