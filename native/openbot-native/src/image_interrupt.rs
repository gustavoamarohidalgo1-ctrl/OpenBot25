use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

type Message = (Option<String>, Option<String>, bool, bool, String);
type Request = (String, String, Vec<String>, Vec<Message>);

fn interrupt_plan(input: &[u8]) -> Option<CString> {
    let (thread, turn, keys, messages): Request = serde_json::from_slice(input).ok()?;
    let prefix = format!("{thread}:{turn}:");
    let operations: Vec<_> = keys.iter().map(|key| key.starts_with(&prefix)).collect();
    let media: Vec<_> = messages
        .iter()
        .map(|(message_turn, item_type, image, video, status)| {
            if message_turn.as_ref() != Some(&turn)
                || matches!(status.as_str(), "completed" | "failed" | "interrupted")
            {
                return None;
            }
            match item_type.as_deref() {
                Some("image_generation") if *image => Some("image"),
                Some("video_generation") if *video => Some("video"),
                _ => None,
            }
        })
        .collect();
    let plan = serde_json::json!({ "operations": operations, "media": media });
    CString::new(plan.to_string()).ok()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_image_interrupt_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| interrupt_plan(unsafe { CStr::from_ptr(input) }.to_bytes()))
        .ok()
        .flatten()
        .map_or(ptr::null_mut(), CString::into_raw)
}
