use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char};

thread_local! {
    static LAST: RefCell<CString> = RefCell::new(CString::default());
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_arguments_fixture_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_arguments_fixture_last() -> *const c_char {
    LAST.with(|last| last.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_arguments_fixture_next(
    input: *const c_char,
    output: *mut c_char,
    capacity: usize,
) -> i32 {
    let result = c"{\"ok\":true,\"result\":{\"value\":\"ok\"}}".to_bytes_with_nul();
    if input.is_null() || output.is_null() || capacity < result.len() {
        return 1;
    }
    LAST.with(|last| last.replace(unsafe { CStr::from_ptr(input) }.to_owned()));
    unsafe { std::ptr::copy_nonoverlapping(result.as_ptr().cast(), output, result.len()) };
    0
}
