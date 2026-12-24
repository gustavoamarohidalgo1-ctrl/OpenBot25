use openbot_turn_slots::decide as handle;
use serde_json::Value;
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_turn_slots_v1(input: *const c_char) -> *mut c_char {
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
    use serde_json::json;

    #[test]
    fn prioritizes_person_over_non_person() {
        let res = handle(&json!({
            "op": "mayStart",
            "free": 1,
            "lane": "lane-a",
            "head": { "person": false, "createdAt": "2026-01-01T00:00:00Z" },
            "others": [
                { "lane": "lane-b", "head": { "person": true, "createdAt": "2026-01-02T00:00:00Z" } }
            ]
        }))
        .expect("mayStart result");
        assert_eq!(res["mayStart"], false);
    }

    #[test]
    fn allows_when_free_exceeds_higher_priority_count() {
        let res = handle(&json!({
            "op": "mayStart",
            "free": 2,
            "lane": "lane-b",
            "head": { "person": true, "createdAt": "2026-01-02T00:00:00Z" },
            "others": [
                { "lane": "lane-a", "head": { "person": true, "createdAt": "2026-01-01T00:00:00Z" } },
                { "lane": "lane-c", "head": null }
            ]
        }))
        .expect("mayStart result");
        assert_eq!(res["mayStart"], true);
    }

    #[test]
    fn supports_utf8_lane_names() {
        let res = handle(&json!({
            "op": "mayStart",
            "free": 1,
            "lane": "agente-α",
            "head": { "person": true, "createdAt": "2026-01-01T00:00:00Z" },
            "others": [
                { "lane": "agente-β", "head": { "person": true, "createdAt": "2026-01-01T00:00:00Z" } }
            ]
        }))
        .expect("utf8 mayStart result");
        assert_eq!(res["mayStart"], true);
    }
}
