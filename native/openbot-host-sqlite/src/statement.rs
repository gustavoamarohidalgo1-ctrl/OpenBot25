use crate::connection::{failure, keep_or_finalize};
use crate::types::{FromSqlError, ValueRef};
use crate::{Connection, Error, FromSql, Params, Result, ToSql, ffi};
use std::ffi::{CStr, c_int};
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};

pub struct Statement<'conn> {
    database: ffi::Database,
    handle: ffi::StatementHandle,
    connection: PhantomData<&'conn Connection>,
}

fn length_of(bytes: &[u8]) -> Result<c_int> {
    c_int::try_from(bytes.len()).map_err(|error| Error::ToSqlConversionFailure(Box::new(error)))
}

impl<'conn> Statement<'conn> {
    pub(crate) fn new(database: ffi::Database, handle: ffi::StatementHandle) -> Self {
        Statement { database, handle, connection: PhantomData }
    }

    fn check(&self, code: c_int) -> Result<()> {
        if code == ffi::SQLITE_OK { Ok(()) } else { Err(failure(self.database, code)) }
    }

    pub(crate) fn bind(&mut self, position: usize, value: &dyn ToSql) -> Result<()> {
        let output = value.to_sql()?;
        let index = c_int::try_from(position).map_err(|error| Error::ToSqlConversionFailure(Box::new(error)))?;
        let code = unsafe {
            match output.value() {
                ValueRef::Null => ffi::bind_null(self.handle, index),
                ValueRef::Integer(number) => ffi::bind_int64(self.handle, index, number),
                ValueRef::Real(number) => ffi::bind_double(self.handle, index, number),
                ValueRef::Text(text) => {
                    ffi::bind_text(self.handle, index, text.as_ptr().cast(), length_of(text)?, ffi::SQLITE_TRANSIENT)
                }
                ValueRef::Blob(data) => {
                    ffi::bind_blob(self.handle, index, data.as_ptr().cast(), length_of(data)?, ffi::SQLITE_TRANSIENT)
                }
            }
        };
        self.check(code)
    }

    pub(crate) fn expect_parameters(&self, given: usize) -> Result<()> {
        let needed = self.parameter_count();
        if needed == given { Ok(()) } else { Err(Error::InvalidParameterCount(given, needed)) }
    }

    pub fn parameter_count(&self) -> usize {
        usize::try_from(unsafe { ffi::bind_parameter_count(self.handle) }).unwrap_or(0)
    }

    pub fn column_count(&self) -> usize {
        usize::try_from(unsafe { ffi::column_count(self.handle) }).unwrap_or(0)
    }

    pub fn column_name(&self, column: usize) -> Result<&str> {
        if column >= self.column_count() {
            return Err(Error::InvalidColumnIndex(column));
        }
        let name = unsafe { ffi::column_name(self.handle, column as c_int) };
        if name.is_null() {
            return Err(Error::InvalidColumnIndex(column));
        }
        unsafe { CStr::from_ptr(name) }.to_str().map_err(|_| Error::InvalidColumnIndex(column))
    }

    pub fn column_names(&self) -> Vec<&str> {
        (0..self.column_count()).filter_map(|column| self.column_name(column).ok()).collect()
    }

    pub fn column_index(&self, name: &str) -> Result<usize> {
        (0..self.column_count())
            .find(|column| self.column_name(*column).is_ok_and(|found| found.eq_ignore_ascii_case(name)))
            .ok_or_else(|| Error::InvalidColumnName(name.to_string()))
    }

    fn rewind(&mut self) {
        unsafe {
            ffi::reset(self.handle);
        }
    }

    fn start(&mut self, params: impl Params) -> Result<()> {
        self.rewind();
        unsafe {
            ffi::clear_bindings(self.handle);
        }
        params.bind_to(self)
    }

    fn step(&mut self) -> Result<bool> {
        match unsafe { ffi::step(self.handle) } {
            ffi::SQLITE_ROW => Ok(true),
            ffi::SQLITE_DONE => Ok(false),
            code => {
                let error = failure(self.database, code);
                self.rewind();
                Err(error)
            }
        }
    }

    pub fn execute(&mut self, params: impl Params) -> Result<usize> {
        self.start(params)?;
        let returned = self.step()?;
        self.rewind();
        if returned {
            return Err(Error::ExecuteReturnedResults);
        }
        Ok(usize::try_from(unsafe { ffi::changes(self.database) }).unwrap_or(0))
    }

    pub fn insert(&mut self, params: impl Params) -> Result<i64> {
        self.execute(params)?;
        Ok(unsafe { ffi::last_insert_rowid(self.database) })
    }

    pub fn query(&mut self, params: impl Params) -> Result<Rows<'_>> {
        self.start(params)?;
        let database = self.database;
        let handle = self.handle;
        Ok(Rows { row: Row { statement: Statement::new(database, handle), owner: PhantomData }, finished: false })
    }

    pub fn query_map<T, P, F>(&mut self, params: P, map: F) -> Result<MappedRows<'_, F>>
    where
        P: Params,
        F: FnMut(&Row<'_>) -> Result<T>,
    {
        Ok(MappedRows { rows: self.query(params)?, map })
    }

    pub fn query_row<T, P, F>(&mut self, params: P, map: F) -> Result<T>
    where
        P: Params,
        F: FnOnce(&Row<'_>) -> Result<T>,
    {
        let mut rows = self.query(params)?;
        match rows.next()? {
            Some(row) => map(row),
            None => Err(Error::QueryReturnedNoRows),
        }
    }

    pub fn exists(&mut self, params: impl Params) -> Result<bool> {
        let mut rows = self.query(params)?;
        Ok(rows.next()?.is_some())
    }

    pub(crate) fn into_handle(self) -> ffi::StatementHandle {
        let handle = self.handle;
        std::mem::forget(self);
        handle
    }
}

impl Drop for Statement<'_> {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                ffi::finalize(self.handle);
            }
        }
    }
}

pub struct CachedStatement<'conn> {
    statement: Option<Statement<'conn>>,
    sql: String,
}

impl<'conn> CachedStatement<'conn> {
    pub(crate) fn new(statement: Statement<'conn>, sql: &str) -> Self {
        CachedStatement { statement: Some(statement), sql: sql.to_string() }
    }
}

impl<'conn> Deref for CachedStatement<'conn> {
    type Target = Statement<'conn>;

    fn deref(&self) -> &Statement<'conn> {
        self.statement.as_ref().expect("the statement is present until drop")
    }
}

impl<'conn> DerefMut for CachedStatement<'conn> {
    fn deref_mut(&mut self) -> &mut Statement<'conn> {
        self.statement.as_mut().expect("the statement is present until drop")
    }
}

impl Drop for CachedStatement<'_> {
    fn drop(&mut self) {
        if let Some(mut statement) = self.statement.take() {
            statement.rewind();
            unsafe {
                ffi::clear_bindings(statement.handle);
            }
            let database = statement.database;
            keep_or_finalize(database, std::mem::take(&mut self.sql), statement.into_handle());
        }
    }
}

pub struct Row<'stmt> {
    statement: Statement<'stmt>,
    owner: PhantomData<&'stmt ()>,
}

pub trait RowIndex {
    fn position(&self, statement: &Statement<'_>) -> Result<usize>;
}

impl RowIndex for usize {
    fn position(&self, statement: &Statement<'_>) -> Result<usize> {
        if *self < statement.column_count() { Ok(*self) } else { Err(Error::InvalidColumnIndex(*self)) }
    }
}

impl RowIndex for &'_ str {
    fn position(&self, statement: &Statement<'_>) -> Result<usize> {
        statement.column_index(self)
    }
}

impl RowIndex for String {
    fn position(&self, statement: &Statement<'_>) -> Result<usize> {
        statement.column_index(self)
    }
}

unsafe fn bytes_at<'a>(data: *const u8, length: c_int) -> &'a [u8] {
    match usize::try_from(length) {
        Ok(length) if length > 0 && !data.is_null() => unsafe { std::slice::from_raw_parts(data, length) },
        _ => &[],
    }
}

impl<'stmt> Row<'stmt> {
    pub fn get_ref<I: RowIndex>(&self, index: I) -> Result<ValueRef<'_>> {
        let column = index.position(&self.statement)? as c_int;
        let handle = self.statement.handle;
        Ok(unsafe {
            match ffi::column_type(handle, column) {
                ffi::SQLITE_INTEGER => ValueRef::Integer(ffi::column_int64(handle, column)),
                ffi::SQLITE_FLOAT => ValueRef::Real(ffi::column_double(handle, column)),
                ffi::SQLITE_TEXT => {
                    let text = ffi::column_text(handle, column);
                    ValueRef::Text(bytes_at(text.cast(), ffi::column_bytes(handle, column)))
                }
                ffi::SQLITE_BLOB => {
                    let data = ffi::column_blob(handle, column);
                    ValueRef::Blob(bytes_at(data.cast(), ffi::column_bytes(handle, column)))
                }
                _ => ValueRef::Null,
            }
        })
    }

    pub fn get<I: RowIndex, T: FromSql>(&self, index: I) -> Result<T> {
        let column = index.position(&self.statement)?;
        let value = self.get_ref(column)?;
        T::column_result(value).map_err(|error| match error {
            FromSqlError::InvalidType => Error::InvalidColumnType(
                column,
                self.statement.column_name(column).unwrap_or_default().to_string(),
                value.data_type(),
            ),
            FromSqlError::OutOfRange(number) => Error::IntegralValueOutOfRange(column, number),
            FromSqlError::Other(cause) => Error::FromSqlConversionFailure(column, value.data_type(), cause),
        })
    }

    pub fn column_count(&self) -> usize {
        self.statement.column_count()
    }

    pub fn column_name(&self, column: usize) -> Result<&str> {
        self.statement.column_name(column)
    }
}

pub struct Rows<'stmt> {
    row: Row<'stmt>,
    finished: bool,
}

impl<'stmt> Rows<'stmt> {
    #[expect(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Option<&Row<'stmt>>> {
        if self.finished {
            return Ok(None);
        }
        match self.row.statement.step() {
            Ok(true) => Ok(Some(&self.row)),
            Ok(false) => {
                self.finished = true;
                self.row.statement.rewind();
                Ok(None)
            }
            Err(error) => {
                self.finished = true;
                Err(error)
            }
        }
    }
}

impl Drop for Rows<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.row.statement.rewind();
        }
        self.row.statement.handle = std::ptr::null_mut();
    }
}

pub struct MappedRows<'stmt, F> {
    rows: Rows<'stmt>,
    map: F,
}

impl<T, F> Iterator for MappedRows<'_, F>
where
    F: FnMut(&Row<'_>) -> Result<T>,
{
    type Item = Result<T>;

    fn next(&mut self) -> Option<Self::Item> {
        match self.rows.next() {
            Ok(Some(row)) => Some((self.map)(row)),
            Ok(None) => None,
            Err(error) => Some(Err(error)),
        }
    }
}
