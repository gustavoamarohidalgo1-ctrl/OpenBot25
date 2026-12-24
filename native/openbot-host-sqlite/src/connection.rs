use crate::statement::{CachedStatement, Row, Statement};
use crate::{Error, Params, Result, ffi};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int};
use std::ops::{BitOr, Deref};
use std::time::{Duration, Instant};

const SAVEPOINT: &str = "openbot_savepoint";
const KEPT_COMMITS: usize = 10_000;
const KEPT_STATEMENTS: usize = 512;

#[derive(Default)]
struct KeptStatements {
    by_sql: HashMap<String, Vec<ffi::StatementHandle>>,
}

thread_local! {
    static KEPT: RefCell<HashMap<usize, KeptStatements>> = RefCell::new(HashMap::new());
    static COMMITS: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
}

pub fn keep_statements(database: ffi::Database) {
    KEPT.with_borrow_mut(|kept| {
        kept.insert(database as usize, KeptStatements::default());
    });
}

pub fn release_statements(database: ffi::Database) {
    let released = KEPT.with_borrow_mut(|kept| kept.remove(&(database as usize)));
    for handle in released.into_iter().flat_map(|kept| kept.by_sql.into_values().flatten()) {
        unsafe {
            ffi::finalize(handle);
        }
    }
}

pub fn take_commits() -> Vec<f64> {
    COMMITS.with_borrow_mut(std::mem::take)
}

fn take_kept(database: ffi::Database, sql: &str) -> Option<ffi::StatementHandle> {
    KEPT.with_borrow_mut(|kept| kept.get_mut(&(database as usize))?.by_sql.get_mut(sql)?.pop())
}

pub(crate) fn keep_or_finalize(database: ffi::Database, sql: String, handle: ffi::StatementHandle) {
    let kept = KEPT.with_borrow_mut(|kept| match kept.get_mut(&(database as usize)) {
        Some(statements) if statements.by_sql.len() < KEPT_STATEMENTS || statements.by_sql.contains_key(&sql) => {
            statements.by_sql.entry(sql).or_default().push(handle);
            true
        }
        _ => false,
    });
    if !kept {
        unsafe {
            ffi::finalize(handle);
        }
    }
}

pub(crate) fn failure(database: ffi::Database, code: c_int) -> Error {
    let (extended, message) = if database.is_null() {
        (code, None)
    } else {
        unsafe {
            let text = ffi::errmsg(database);
            let message = (!text.is_null()).then(|| CStr::from_ptr(text).to_string_lossy().into_owned());
            (ffi::extended_errcode(database), message)
        }
    };
    let extended_code = if extended == ffi::SQLITE_OK { code } else { extended };
    Error::SqliteFailure(ffi::Error { code: extended_code & 0xff, extended_code }, message)
}

#[derive(Clone, Copy)]
pub struct OpenFlags(c_int);

impl OpenFlags {
    pub const SQLITE_OPEN_READ_ONLY: OpenFlags = OpenFlags(0x1);
    pub const SQLITE_OPEN_READ_WRITE: OpenFlags = OpenFlags(0x2);
    pub const SQLITE_OPEN_CREATE: OpenFlags = OpenFlags(0x4);
}

impl BitOr for OpenFlags {
    type Output = OpenFlags;

    fn bitor(self, other: OpenFlags) -> OpenFlags {
        OpenFlags(self.0 | other.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TransactionBehavior {
    Deferred,
    Immediate,
    Exclusive,
}

pub struct Connection {
    database: ffi::Database,
    owned: bool,
}

unsafe impl Send for Connection {}

impl Connection {
    pub unsafe fn from_host(database: ffi::Database) -> Connection {
        Connection { database, owned: false }
    }

    pub fn open_with_flags(path: &str, flags: OpenFlags) -> Result<Connection> {
        let path = CString::new(path).map_err(|_| Error::InvalidText)?;
        let mut database = std::ptr::null_mut();
        let code = unsafe { ffi::open_v2(path.as_ptr(), &mut database, flags.0, std::ptr::null()) };
        if code != ffi::SQLITE_OK {
            let error = failure(database, code);
            if !database.is_null() {
                unsafe {
                    ffi::close_v2(database);
                }
            }
            return Err(error);
        }
        Ok(Connection { database, owned: true })
    }

    pub fn open(path: &str) -> Result<Connection> {
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)
    }

    pub fn open_in_memory() -> Result<Connection> {
        Connection::open(":memory:")
    }

    pub fn handle(&self) -> ffi::Database {
        self.database
    }

    pub fn busy_timeout(&self, timeout: Duration) -> Result<()> {
        let milliseconds = c_int::try_from(timeout.as_millis()).unwrap_or(c_int::MAX);
        self.check(unsafe { ffi::busy_timeout(self.database, milliseconds) })
    }

    pub fn is_autocommit(&self) -> bool {
        unsafe { ffi::get_autocommit(self.database) != 0 }
    }

    pub fn last_insert_rowid(&self) -> i64 {
        unsafe { ffi::last_insert_rowid(self.database) }
    }

    pub fn changes(&self) -> u64 {
        u64::try_from(unsafe { ffi::changes(self.database) }).unwrap_or(0)
    }

    fn check(&self, code: c_int) -> Result<()> {
        if code == ffi::SQLITE_OK { Ok(()) } else { Err(failure(self.database, code)) }
    }

    fn compile<'a>(&self, sql: &'a str, flags: u32) -> Result<(ffi::StatementHandle, &'a str)> {
        let length = c_int::try_from(sql.len()).map_err(|error| Error::ToSqlConversionFailure(Box::new(error)))?;
        let mut handle = std::ptr::null_mut();
        let mut tail: *const c_char = std::ptr::null();
        let start: *const c_char = sql.as_ptr().cast();
        self.check(unsafe { ffi::prepare_v3(self.database, start, length, flags, &mut handle, &mut tail) })?;
        let used = if tail.is_null() { sql.len() } else { tail as usize - start as usize };
        Ok((handle, sql.get(used..).unwrap_or("")))
    }

    pub fn prepare(&self, sql: &str) -> Result<Statement<'_>> {
        let (handle, _) = self.compile(sql, 0)?;
        if handle.is_null() {
            return Err(failure(self.database, ffi::SQLITE_MISUSE));
        }
        Ok(Statement::new(self.database, handle))
    }

    pub fn prepare_cached(&self, sql: &str) -> Result<CachedStatement<'_>> {
        let handle = match take_kept(self.database, sql) {
            Some(handle) => handle,
            None => self.compile(sql, ffi::SQLITE_PREPARE_PERSISTENT)?.0,
        };
        if handle.is_null() {
            return Err(failure(self.database, ffi::SQLITE_MISUSE));
        }
        Ok(CachedStatement::new(Statement::new(self.database, handle), sql))
    }

    pub fn execute(&self, sql: &str, params: impl Params) -> Result<usize> {
        self.prepare(sql)?.execute(params)
    }

    pub fn execute_batch(&self, sql: &str) -> Result<()> {
        let mut rest = sql;
        while !rest.trim().is_empty() {
            let (handle, tail) = self.compile(rest, 0)?;
            rest = tail;
            if handle.is_null() {
                continue;
            }
            let mut statement = Statement::new(self.database, handle);
            let mut rows = statement.query(())?;
            while rows.next()?.is_some() {}
        }
        Ok(())
    }

    pub fn query_row<T, P, F>(&self, sql: &str, params: P, map: F) -> Result<T>
    where
        P: Params,
        F: FnOnce(&Row<'_>) -> Result<T>,
    {
        self.prepare(sql)?.query_row(params, map)
    }

    pub fn transaction(&mut self) -> Result<Transaction<'_>> {
        self.unchecked_transaction()
    }

    pub fn transaction_with_behavior(&mut self, behavior: TransactionBehavior) -> Result<Transaction<'_>> {
        Transaction::begin(self, behavior)
    }

    pub fn unchecked_transaction(&self) -> Result<Transaction<'_>> {
        Transaction::begin(self, TransactionBehavior::Immediate)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if self.owned {
            release_statements(self.database);
            unsafe {
                ffi::close_v2(self.database);
            }
        }
    }
}

pub struct Transaction<'conn> {
    connection: &'conn Connection,
    nested: bool,
    open: bool,
}

impl<'conn> Transaction<'conn> {
    fn begin(connection: &'conn Connection, behavior: TransactionBehavior) -> Result<Transaction<'conn>> {
        let nested = !connection.is_autocommit();
        if nested {
            connection.execute_batch(&format!("SAVEPOINT {SAVEPOINT}"))?;
        } else {
            connection.execute_batch(match behavior {
                TransactionBehavior::Deferred => "BEGIN DEFERRED",
                TransactionBehavior::Immediate => "BEGIN IMMEDIATE",
                TransactionBehavior::Exclusive => "BEGIN EXCLUSIVE",
            })?;
        }
        Ok(Transaction { connection, nested, open: true })
    }

    pub fn commit(mut self) -> Result<()> {
        if self.nested {
            self.connection.execute_batch(&format!("RELEASE {SAVEPOINT}"))?;
        } else {
            let started = Instant::now();
            self.connection.execute_batch("COMMIT")?;
            COMMITS.with_borrow_mut(|commits| {
                if commits.len() < KEPT_COMMITS {
                    commits.push(started.elapsed().as_secs_f64() * 1000.0);
                }
            });
        }
        self.open = false;
        Ok(())
    }

    pub fn rollback(mut self) -> Result<()> {
        self.undo()
    }

    fn undo(&mut self) -> Result<()> {
        self.open = false;
        if self.connection.is_autocommit() {
            return Ok(());
        }
        if self.nested {
            self.connection.execute_batch(&format!("ROLLBACK TO {SAVEPOINT}; RELEASE {SAVEPOINT}"))
        } else {
            self.connection.execute_batch("ROLLBACK")
        }
    }
}

impl Deref for Transaction<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.connection
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        if self.open {
            let _ = self.undo();
        }
    }
}
