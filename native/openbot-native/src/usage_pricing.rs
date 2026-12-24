#[path = "../../openbot-stores/src/reading/prices.rs"]
mod prices;

use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn input_price(request: &[u8]) -> Option<CString> {
    let (provider, model): (String, String) = serde_json::from_slice(request).ok()?;
    let price = prices::price_of(&provider, &model)?;
    CString::new(price["short"]["input"].to_string()).ok()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_input_price_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| input_price(unsafe { CStr::from_ptr(input) }.to_bytes()))
        .ok()
        .flatten()
        .map_or(ptr::null_mut(), CString::into_raw)
}
