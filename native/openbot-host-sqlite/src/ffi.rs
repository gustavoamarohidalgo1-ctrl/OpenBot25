use crate::index;
use std::ffi::{c_char, c_int, c_uint, c_void};
use std::fmt;
use std::sync::atomic::{AtomicPtr, Ordering};

pub const SQLITE_OK: c_int = 0;
pub const SQLITE_ERROR: c_int = 1;
pub const SQLITE_MISUSE: c_int = 21;
pub const SQLITE_ROW: c_int = 100;
pub const SQLITE_DONE: c_int = 101;
pub const SQLITE_PREPARE_PERSISTENT: c_uint = 1;
pub const SQLITE_INTEGER: c_int = 1;
pub const SQLITE_FLOAT: c_int = 2;
pub const SQLITE_TEXT: c_int = 3;
pub const SQLITE_BLOB: c_int = 4;
pub const SQLITE_UTF8: c_int = 1;
pub const SQLITE_DETERMINISTIC: c_int = 0x800;
pub const SQLITE_DIRECTONLY: c_int = 0x80000;
pub const SQLITE_TRANSIENT: isize = -1;

pub type Database = *mut c_void;
pub type StatementHandle = *mut c_void;
pub type ContextHandle = *mut c_void;
pub type ValueHandle = *mut c_void;
pub type Scalar = unsafe extern "C" fn(ContextHandle, c_int, *mut ValueHandle);
pub type Destroy = unsafe extern "C" fn(*mut c_void);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error {
    pub code: c_int,
    pub extended_code: c_int,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "SQLite error {}", self.extended_code)
    }
}

static ROUTINES: AtomicPtr<*const c_void> = AtomicPtr::new(std::ptr::null_mut());

pub fn install(routines: *const *const c_void) {
    ROUTINES.store(routines.cast_mut(), Ordering::Release);
}

pub fn is_installed() -> bool {
    !ROUTINES.load(Ordering::Acquire).is_null()
}

unsafe fn routine(slot: usize) -> *const c_void {
    let routines = ROUTINES.load(Ordering::Acquire);
    assert!(!routines.is_null(), "The host database is not attached.");
    unsafe { *routines.add(slot) }
}

macro_rules! routines {
    ($($name:ident = $slot:ident($($argument:ident: $kind:ty),*) $(-> $result:ty)?;)*) => {
        $(
            pub unsafe fn $name($($argument: $kind),*) $(-> $result)? {
                unsafe {
                    let call: unsafe extern "C" fn($($kind),*) $(-> $result)? = std::mem::transmute(routine(index::$slot));
                    call($($argument),*)
                }
            }
        )*
    };
}

routines! {
    bind_blob = BIND_BLOB(statement: StatementHandle, position: c_int, data: *const c_void, length: c_int, lifetime: isize) -> c_int;
    bind_double = BIND_DOUBLE(statement: StatementHandle, position: c_int, value: f64) -> c_int;
    bind_int64 = BIND_INT64(statement: StatementHandle, position: c_int, value: i64) -> c_int;
    bind_null = BIND_NULL(statement: StatementHandle, position: c_int) -> c_int;
    bind_text = BIND_TEXT(statement: StatementHandle, position: c_int, data: *const c_char, length: c_int, lifetime: isize) -> c_int;
    bind_parameter_count = BIND_PARAMETER_COUNT(statement: StatementHandle) -> c_int;
    busy_timeout = BUSY_TIMEOUT(database: Database, milliseconds: c_int) -> c_int;
    changes = CHANGES(database: Database) -> c_int;
    clear_bindings = CLEAR_BINDINGS(statement: StatementHandle) -> c_int;
    close_v2 = CLOSE_V2(database: Database) -> c_int;
    column_blob = COLUMN_BLOB(statement: StatementHandle, column: c_int) -> *const c_void;
    column_bytes = COLUMN_BYTES(statement: StatementHandle, column: c_int) -> c_int;
    column_count = COLUMN_COUNT(statement: StatementHandle) -> c_int;
    column_double = COLUMN_DOUBLE(statement: StatementHandle, column: c_int) -> f64;
    column_int64 = COLUMN_INT64(statement: StatementHandle, column: c_int) -> i64;
    column_name = COLUMN_NAME(statement: StatementHandle, column: c_int) -> *const c_char;
    column_text = COLUMN_TEXT(statement: StatementHandle, column: c_int) -> *const c_char;
    column_type = COLUMN_TYPE(statement: StatementHandle, column: c_int) -> c_int;
    create_function_v2 = CREATE_FUNCTION_V2(database: Database, name: *const c_char, arguments: c_int, flags: c_int, data: *mut c_void, call: Option<Scalar>, step: *const c_void, last: *const c_void, destroy: Option<Destroy>) -> c_int;
    errmsg = ERRMSG(database: Database) -> *const c_char;
    extended_errcode = EXTENDED_ERRCODE(database: Database) -> c_int;
    finalize = FINALIZE(statement: StatementHandle) -> c_int;
    get_autocommit = GET_AUTOCOMMIT(database: Database) -> c_int;
    last_insert_rowid = LAST_INSERT_ROWID(database: Database) -> i64;
    open_v2 = OPEN_V2(path: *const c_char, database: *mut Database, flags: c_int, vfs: *const c_char) -> c_int;
    prepare_v3 = PREPARE_V3(database: Database, sql: *const c_char, length: c_int, flags: c_uint, statement: *mut StatementHandle, tail: *mut *const c_char) -> c_int;
    reset = RESET(statement: StatementHandle) -> c_int;
    result_blob = RESULT_BLOB(context: ContextHandle, data: *const c_void, length: c_int, lifetime: isize);
    result_double = RESULT_DOUBLE(context: ContextHandle, value: f64);
    result_error = RESULT_ERROR(context: ContextHandle, data: *const c_char, length: c_int);
    result_int64 = RESULT_INT64(context: ContextHandle, value: i64);
    result_null = RESULT_NULL(context: ContextHandle);
    result_text = RESULT_TEXT(context: ContextHandle, data: *const c_char, length: c_int, lifetime: isize);
    step = STEP(statement: StatementHandle) -> c_int;
    user_data = USER_DATA(context: ContextHandle) -> *mut c_void;
    value_blob = VALUE_BLOB(value: ValueHandle) -> *const c_void;
    value_bytes = VALUE_BYTES(value: ValueHandle) -> c_int;
    value_double = VALUE_DOUBLE(value: ValueHandle) -> f64;
    value_int64 = VALUE_INT64(value: ValueHandle) -> i64;
    value_text = VALUE_TEXT(value: ValueHandle) -> *const c_char;
    value_type = VALUE_TYPE(value: ValueHandle) -> c_int;
}
