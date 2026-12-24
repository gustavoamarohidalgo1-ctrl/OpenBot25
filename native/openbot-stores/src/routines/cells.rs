use super::unavailable;
use crate::failure::{Failure, Outcome};
use crate::js_text::number_value;
use rusqlite::types::FromSql;
use rusqlite::{Connection, OptionalExtension, Params, Row};
use serde_json::Value;

pub struct Cells<'r, 's>(&'r Row<'s>);

impl Cells<'_, '_> {
    fn read<T: FromSql>(&self, column: &str) -> Outcome<T> {
        self.0.get(column).map_err(|error| match error {
            rusqlite::Error::InvalidColumnType(..) => unavailable(),
            other => other.into(),
        })
    }

    pub fn text(&self, column: &str) -> Outcome<String> {
        self.read(column)
    }

    pub fn optional_text(&self, column: &str) -> Outcome<Option<String>> {
        self.read(column)
    }

    pub fn integer(&self, column: &str) -> Outcome<i64> {
        self.read(column)
    }

    pub fn number(&self, column: &str) -> Outcome<f64> {
        self.read(column)
    }

    pub fn optional_number(&self, column: &str) -> Outcome<Option<f64>> {
        self.read(column)
    }

    pub fn number_value(&self, column: &str) -> Outcome<Value> {
        match self.number(column)? {
            number if number.is_finite() => Ok(number_value(number)),
            _ => Err(unavailable()),
        }
    }

    pub fn known(&self, column: &str, values: &[&'static str]) -> Outcome<&'static str> {
        let text = self.text(column)?;
        values.iter().copied().find(|value| *value == text).ok_or_else(unavailable)
    }

    pub fn known_or(&self, column: &str, values: &[&'static str], other: &'static str) -> Outcome<&'static str> {
        let text = self.text(column)?;
        Ok(values.iter().copied().find(|value| *value == text).unwrap_or(other))
    }
}

pub fn all<T>(
    db: &Connection,
    sql: &str,
    params: impl Params,
    read: impl Fn(&Cells<'_, '_>) -> Outcome<T>,
) -> Outcome<Vec<T>> {
    let mut statement = db.prepare_cached(sql)?;
    let mut rows = statement.query(params)?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        found.push(read(&Cells(row))?);
    }
    Ok(found)
}

pub fn one<T>(
    db: &Connection,
    sql: &str,
    params: impl Params,
    read: impl Fn(&Cells<'_, '_>) -> Outcome<T>,
) -> Outcome<Option<T>> {
    let mut statement = db.prepare_cached(sql)?;
    let read_row = |row: &Row<'_>| Ok(read(&Cells(row)));
    statement.query_row(params, read_row).optional().map_err(Failure::from)?.transpose()
}

pub fn has_row(db: &Connection, sql: &str, params: impl Params) -> Outcome<bool> {
    Ok(db.prepare_cached(sql)?.exists(params)?)
}

pub fn change(db: &Connection, sql: &str, params: impl Params) -> Outcome<usize> {
    Ok(db.prepare_cached(sql)?.execute(params)?)
}
