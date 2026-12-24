mod connection;
pub mod ffi;
pub mod functions;
mod index;
mod params;
mod statement;
pub mod types;

pub use connection::{
    Connection, OpenFlags, Transaction, TransactionBehavior, keep_statements, release_statements, take_commits,
};
pub use params::{Params, ParamsFromIter, params_from_iter};
pub use statement::{CachedStatement, MappedRows, Row, RowIndex, Rows, Statement};
pub use types::{FromSql, ToSql};

use std::ffi::c_int;
use std::fmt;
use types::Type;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug)]
pub enum Error {
    SqliteFailure(ffi::Error, Option<String>),
    SqlInputError {
        error: ffi::Error,
        msg: String,
        sql: String,
        offset: c_int,
    },
    FromSqlConversionFailure(usize, Type, Box<dyn std::error::Error + Send + Sync + 'static>),
    IntegralValueOutOfRange(usize, i64),
    ToSqlConversionFailure(Box<dyn std::error::Error + Send + Sync + 'static>),
    InvalidParameterCount(usize, usize),
    InvalidColumnIndex(usize),
    InvalidColumnName(String),
    InvalidColumnType(usize, String, Type),
    QueryReturnedNoRows,
    ExecuteReturnedResults,
    InvalidQuery,
    InvalidText,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::SqliteFailure(error, None) => error.fmt(formatter),
            Error::SqliteFailure(_, Some(message)) => formatter.write_str(message),
            Error::SqlInputError { msg, sql, offset, .. } => write!(formatter, "{msg} in {sql} at offset {offset}"),
            Error::FromSqlConversionFailure(column, kind, error) => {
                write!(formatter, "Conversion error from type {kind} at index: {column}, {error}")
            }
            Error::IntegralValueOutOfRange(column, value) => {
                write!(formatter, "Integer {value} out of range at index {column}")
            }
            Error::ToSqlConversionFailure(error) => error.fmt(formatter),
            Error::InvalidParameterCount(given, needed) => {
                write!(formatter, "Wrong number of parameters passed to query. Got {given}, needed {needed}")
            }
            Error::InvalidColumnIndex(column) => write!(formatter, "Invalid column index: {column}"),
            Error::InvalidColumnName(name) => write!(formatter, "Invalid column name: {name}"),
            Error::InvalidColumnType(column, name, kind) => {
                write!(formatter, "Invalid column type {kind} at index: {column}, name: {name}")
            }
            Error::QueryReturnedNoRows => formatter.write_str("Query returned no rows"),
            Error::ExecuteReturnedResults => {
                formatter.write_str("Execute returned results - did you mean to call query?")
            }
            Error::InvalidQuery => formatter.write_str("Query is not read-only"),
            Error::InvalidText => formatter.write_str("The text contains a zero byte"),
        }
    }
}

impl std::error::Error for Error {}

pub trait OptionalExtension<T> {
    fn optional(self) -> Result<Option<T>>;
}

impl<T> OptionalExtension<T> for Result<T> {
    fn optional(self) -> Result<Option<T>> {
        match self {
            Ok(value) => Ok(Some(value)),
            Err(Error::QueryReturnedNoRows) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

#[macro_export]
macro_rules! params {
    () => {
        &[] as &[&dyn $crate::ToSql]
    };
    ($($param:expr),+ $(,)?) => {
        &[$(&$param as &dyn $crate::ToSql),+] as &[&dyn $crate::ToSql]
    };
}
