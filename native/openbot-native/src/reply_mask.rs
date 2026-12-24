use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

#[path = "../../openbot-reply-mask/src/boundary.rs"]
mod boundary;
use boundary::{last_space_end, settled_boundary};

fn visible_end(tail: &str, hold_back: isize) -> usize {
    let units: Vec<u16> = tail.encode_utf16().collect();
    let limit = units.len() as isize - hold_back.max(0);
    last_space_end(&units, 0, limit)
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "settledBoundary" => {
            let raw = request.get("raw")?.as_str()?;
            let settled = request.get("settled")?.as_i64()?.max(0) as usize;
            Some(json!({ "boundary": settled_boundary(raw, settled) }))
        }
        "visibleEnd" => {
            let tail = request.get("tail")?.as_str()?;
            let hold_back = request.get("holdBack")?.as_i64()? as isize;
            Some(json!({ "end": visible_end(tail, hold_back) }))
        }
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_reply_mask_v1(input: *const c_char) -> *mut c_char {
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
    fn settled_boundary_stays_at_zero_for_short_text() {
        assert_eq!(settled_boundary("hello world ", 0), 0);
    }

    #[test]
    fn settled_boundary_advances_to_last_space_before_distant() {
        let text = "word ".repeat(300);
        let boundary = settled_boundary(&text, 0);
        assert!(boundary > 0);
        assert!(boundary <= text.len() - 1024);
        assert_eq!(text.as_bytes()[boundary - 1], b' ');
    }

    #[test]
    fn settled_boundary_holds_before_open_pem_block() {
        let prefix = "intro ";
        let pem = format!(
            "{prefix}-----BEGIN PRIVATE KEY-----\n{}\n",
            "A".repeat(2000)
        );
        assert_eq!(settled_boundary(&pem, 0), prefix.len());
    }

    #[test]
    fn settled_boundary_forces_progress_for_unspaced_long_tail() {
        let text = "a".repeat(8192 + 50);
        assert_eq!(settled_boundary(&text, 0), text.len() - 1024);
    }

    #[test]
    fn visible_end_respects_hold_back_and_utf16_units() {
        let tail = "hello 🚀 world next";
        let end = visible_end(tail, 4);
        assert_eq!(end, "hello 🚀 world ".encode_utf16().count());
    }
}
