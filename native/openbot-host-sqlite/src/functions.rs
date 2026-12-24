use crate::connection::failure;
use crate::types::{FromSqlError, ToSqlOutput, Value, ValueRef};
use crate::{Connection, Error, FromSql, Result, ToSql, ffi};
use std::ffi::{CString, c_int, c_void};
use std::ops::BitOr;
use std::panic::{AssertUnwindSafe, catch_unwind};

#[derive(Clone, Copy)]
pub struct FunctionFlags(c_int);

impl FunctionFlags {
    pub const SQLITE_UTF8: FunctionFlags = FunctionFlags(ffi::SQLITE_UTF8);
    pub const SQLITE_DETERMINISTIC: FunctionFlags = FunctionFlags(ffi::SQLITE_DETERMINISTIC);
    pub const SQLITE_DIRECTONLY: FunctionFlags = FunctionFlags(ffi::SQLITE_DIRECTONLY);
}

impl BitOr for FunctionFlags {
    type Output = FunctionFlags;

    fn bitor(self, other: FunctionFlags) -> FunctionFlags {
        FunctionFlags(self.0 | other.0)
    }
}

pub struct Context<'a> {
    arguments: &'a [ffi::ValueHandle],
}

impl Context<'_> {
    pub fn len(&self) -> usize {
        self.arguments.len()
    }

    pub fn is_empty(&self) -> bool {
        self.arguments.is_empty()
    }

    pub fn get_raw(&self, index: usize) -> ValueRef<'_> {
        let handle = self.arguments[index];
        unsafe {
            let bytes = |data: *const u8| -> &[u8] {
                match usize::try_from(ffi::value_bytes(handle)) {
                    Ok(length) if length > 0 && !data.is_null() => std::slice::from_raw_parts(data, length),
                    _ => &[],
                }
            };
            match ffi::value_type(handle) {
                ffi::SQLITE_INTEGER => ValueRef::Integer(ffi::value_int64(handle)),
                ffi::SQLITE_FLOAT => ValueRef::Real(ffi::value_double(handle)),
                ffi::SQLITE_TEXT => ValueRef::Text(bytes(ffi::value_text(handle).cast())),
                ffi::SQLITE_BLOB => ValueRef::Blob(bytes(ffi::value_blob(handle).cast())),
                _ => ValueRef::Null,
            }
        }
    }

    pub fn get<T: FromSql>(&self, index: usize) -> Result<T> {
        let value = self.get_raw(index);
        T::column_result(value).map_err(|error| match error {
            FromSqlError::OutOfRange(number) => Error::IntegralValueOutOfRange(index, number),
            FromSqlError::Other(cause) => Error::FromSqlConversionFailure(index, value.data_type(), cause),
            FromSqlError::InvalidType => Error::InvalidColumnType(index, String::new(), value.data_type()),
        })
    }
}

unsafe fn answer(context: ffi::ContextHandle, value: ValueRef<'_>) {
    unsafe {
        match value {
            ValueRef::Null => ffi::result_null(context),
            ValueRef::Integer(number) => ffi::result_int64(context, number),
            ValueRef::Real(number) => ffi::result_double(context, number),
            ValueRef::Text(text) => match c_int::try_from(text.len()) {
                Ok(length) => ffi::result_text(context, text.as_ptr().cast(), length, ffi::SQLITE_TRANSIENT),
                Err(_) => refuse(context, "The text is too large."),
            },
            ValueRef::Blob(data) => match c_int::try_from(data.len()) {
                Ok(length) => ffi::result_blob(context, data.as_ptr().cast(), length, ffi::SQLITE_TRANSIENT),
                Err(_) => refuse(context, "The value is too large."),
            },
        }
    }
}

unsafe fn refuse(context: ffi::ContextHandle, message: &str) {
    let length = c_int::try_from(message.len()).unwrap_or(0);
    unsafe { ffi::result_error(context, message.as_ptr().cast(), length) }
}

unsafe extern "C" fn invoke<F, T>(context: ffi::ContextHandle, count: c_int, values: *mut ffi::ValueHandle)
where
    F: Fn(&Context<'_>) -> Result<T>,
    T: ToSql,
{
    unsafe {
        let call = &*ffi::user_data(context).cast::<F>();
        let arguments = match usize::try_from(count) {
            Ok(count) if count > 0 => std::slice::from_raw_parts(values, count),
            _ => &[],
        };
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let result = call(&Context { arguments })?;
            let output: Value = match result.to_sql()? {
                ToSqlOutput::Borrowed(value) => value.into(),
                ToSqlOutput::Owned(value) => value,
            };
            Ok::<Value, Error>(output)
        }));
        match outcome {
            Ok(Ok(value)) => answer(context, ValueRef::from(&value)),
            Ok(Err(error)) => refuse(context, &error.to_string()),
            Err(_) => refuse(context, "The database function stopped."),
        }
    }
}

unsafe extern "C" fn discard<F>(data: *mut c_void) {
    drop(unsafe { Box::from_raw(data.cast::<F>()) });
}

impl Connection {
    pub fn create_scalar_function<F, T>(
        &self,
        name: &str,
        arguments: c_int,
        flags: FunctionFlags,
        function: F,
    ) -> Result<()>
    where
        F: Fn(&Context<'_>) -> Result<T> + Send + 'static,
        T: ToSql,
    {
        let name = CString::new(name).map_err(|_| Error::InvalidText)?;
        let data = Box::into_raw(Box::new(function)).cast::<c_void>();
        let code = unsafe {
            ffi::create_function_v2(
                self.handle(),
                name.as_ptr(),
                arguments,
                flags.0,
                data,
                Some(invoke::<F, T>),
                std::ptr::null(),
                std::ptr::null(),
                Some(discard::<F>),
            )
        };
        if code == ffi::SQLITE_OK { Ok(()) } else { Err(failure(self.handle(), code)) }
    }
}
