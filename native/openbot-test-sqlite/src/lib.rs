use std::ffi::c_char;

#[unsafe(no_mangle)]
pub extern "C" fn openbot_test_sqlite_version() -> *const c_char {
    unsafe { libsqlite3_sys::sqlite3_libversion() }
}
