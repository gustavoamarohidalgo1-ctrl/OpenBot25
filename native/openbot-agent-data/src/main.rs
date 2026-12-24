use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::Number;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const METADATA_TABLE: &str = "openbot_metadata";
const SCHEMA_VERSION: i64 = 1;
const MAX_OPEN_DATABASES: usize = 8;
const SQLITE_BUSY: i32 = 5;
const SQLITE_FULL: i32 = 13;
const SQLITE_READONLY: i32 = 8;
const SQLITE_READONLY_ROLLBACK: i32 = 776;

#[derive(Deserialize)]
struct Limits {
    #[serde(rename = "maxRows")]
    max_rows: usize,
    #[serde(rename = "maxResultBytes")]
    max_result_bytes: usize,
    #[serde(rename = "maxCellChars")]
    max_cell_chars: usize,
    #[serde(rename = "maxPageCount")]
    max_page_count: i64,
    #[serde(rename = "busyTimeoutMs")]
    busy_timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Parameter {
    Null,
    Number(f64),
    Text(String),
}

#[derive(Deserialize)]
struct StatementRequest {
    id: u64,
    #[serde(rename = "databasePath")]
    database_path: String,
    mode: String,
    provision: bool,
    #[serde(rename = "protectedTables")]
    protected_tables: Vec<String>,
    sql: String,
    parameters: Vec<Parameter>,
    limits: Limits,
}

#[derive(Deserialize)]
struct CloseRequest {
    id: u64,
    #[serde(rename = "databasePath")]
    database_path: String,
}

#[derive(Deserialize)]
struct IntegrityRequest {
    id: u64,
    #[serde(rename = "databasePath")]
    database_path: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum Request {
    Statement(StatementRequest),
    Close(CloseRequest),
    IntegrityCheck(IntegrityRequest),
}

#[derive(Serialize)]
#[serde(untagged)]
enum Cell {
    Null,
    Number(Number),
    Text(String),
    Blob {
        #[serde(rename = "blobBytes")]
        blob_bytes: usize,
    },
}

#[derive(Serialize)]
struct Rows {
    columns: Vec<String>,
    rows: Vec<Vec<Cell>>,
    truncated: bool,
    changes: u64,
    #[serde(rename = "lastInsertRowid")]
    last_insert_rowid: Option<i64>,
}

#[derive(Serialize, Clone)]
struct Failure {
    kind: &'static str,
    message: String,
    #[serde(rename = "sqliteCode", skip_serializing_if = "Option::is_none")]
    sqlite_code: Option<i32>,
}

#[derive(Serialize)]
struct Answer {
    id: u64,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Rows>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<Failure>,
}

struct HostFailure {
    failure: Failure,
}

impl HostFailure {
    fn new(kind: &'static str, message: impl Into<String>, sqlite_code: Option<i32>) -> Self {
        Self {
            failure: Failure {
                kind,
                message: message.into(),
                sqlite_code,
            },
        }
    }
}

type HostResult<T> = Result<T, HostFailure>;

struct OpenDatabase {
    connection: Connection,
    last_used: u64,
}

#[derive(Default)]
struct AuthState {
    provisioning: bool,
    protected: HashSet<String>,
}

struct Host {
    open: HashMap<String, OpenDatabase>,
    auth: Arc<Mutex<AuthState>>,
    clock: u64,
}

fn owned_by_another(table: &str, state: &AuthState) -> Authorization {
    if state.provisioning {
        return Authorization::Allow;
    }
    let name = table.to_ascii_lowercase();
    if name == METADATA_TABLE || state.protected.contains(&name) {
        Authorization::Deny
    } else {
        Authorization::Allow
    }
}

fn authorize(context: AuthContext<'_>, state: &AuthState) -> Authorization {
    match context.action {
        AuthAction::Attach { .. } | AuthAction::Detach { .. } => Authorization::Deny,
        AuthAction::Pragma {
            pragma_name,
            pragma_value,
        } => match pragma_value {
            None if matches!(pragma_name.to_ascii_lowercase().as_str(), "data_version" | "page_size") => {
                Authorization::Allow
            }
            _ => Authorization::Deny,
        },
        AuthAction::CreateVtable { module_name, .. } => {
            if matches!(
                module_name.to_ascii_lowercase().as_str(),
                "fts5" | "fts5vocab" | "rtree" | "rtreecheck"
            ) {
                Authorization::Allow
            } else {
                Authorization::Deny
            }
        }
        AuthAction::Function { function_name } => {
            if matches!(
                function_name.to_ascii_lowercase().as_str(),
                "load_extension" | "readfile" | "writefile" | "edit" | "fts3_tokenizer"
            ) {
                Authorization::Deny
            } else {
                Authorization::Allow
            }
        }
        AuthAction::Insert { table_name } | AuthAction::Update { table_name, .. } | AuthAction::Delete { table_name } => {
            if table_name.eq_ignore_ascii_case(METADATA_TABLE) && !(state.provisioning && context.accessor.is_none()) {
                Authorization::Deny
            } else {
                Authorization::Allow
            }
        }
        AuthAction::DropTable { table_name } | AuthAction::DropVtable { table_name, .. } => {
            owned_by_another(table_name, state)
        }
        AuthAction::AlterTable { table_name, .. } => owned_by_another(table_name, state),
        AuthAction::CreateTrigger { table_name, .. }
        | AuthAction::DropTrigger { table_name, .. }
        | AuthAction::DropTempTrigger { table_name, .. } => owned_by_another(table_name, state),
        AuthAction::CreateTempTrigger { .. } => Authorization::Deny,
        _ => Authorization::Allow,
    }
}

fn error_parts(error: &rusqlite::Error) -> (String, Option<i32>) {
    match error {
        rusqlite::Error::SqlInputError {
            error: sqlite_error,
            msg,
            ..
        } => (msg.clone(), Some(sqlite_error.extended_code)),
        rusqlite::Error::SqliteFailure(code, message) => (
            message.clone().unwrap_or_else(|| error.to_string()),
            Some(code.extended_code),
        ),
        other => (other.to_string(), None),
    }
}

fn error_code(error: &rusqlite::Error) -> Option<i32> {
    error_parts(error).1
}

fn error_message(error: &rusqlite::Error) -> String {
    error_parts(error).0
}

fn redact(failure: Failure, database_path: &str) -> Failure {
    Failure {
        message: failure
            .message
            .replace(database_path, Path::new(database_path).file_name().and_then(|name| name.to_str()).unwrap_or("database")),
        ..failure
    }
}

fn to_failure(error: &rusqlite::Error, request: &StatementRequest) -> Failure {
    let code = error_code(error);
    let message = error_message(error);
    let primary = code.map(|value| value & 0xff);
    if primary == Some(SQLITE_FULL) {
        return Failure {
            kind: "size-limit",
            message: "The shared database reached its 256 MB limit. Delete rows or tables that are no longer needed."
                .to_string(),
            sqlite_code: code,
        };
    }
    if request.mode == "write" && primary == Some(SQLITE_READONLY) {
        return Failure {
            kind: "sqlite",
            message: "Nothing was saved, because OpenBot does not have permission to change the shared tables file or its Data folder. The user account that runs OpenBot needs permission to change that folder and the files in it.".to_string(),
            sqlite_code: code,
        };
    }
    if code == Some(SQLITE_BUSY) {
        return Failure {
            kind: "busy",
            message: "The shared database was busy with another statement. Try the call again.".to_string(),
            sqlite_code: code,
        };
    }
    if message.to_ascii_lowercase().contains("not authorized") {
        return Failure {
            kind: "not-authorized",
            message: "SQLite refused part of this statement. ATTACH, DETACH, PRAGMA, VACUUM, extensions, and TEMP triggers are not available, and a table another agent created cannot be dropped, altered, or given a trigger.".to_string(),
            sqlite_code: code,
        };
    }
    redact(
        Failure {
            kind: "sqlite",
            message,
            sqlite_code: code,
        },
        &request.database_path,
    )
}

fn to_host_failure(error: &rusqlite::Error, request: &StatementRequest) -> HostFailure {
    let failure = to_failure(error, request);
    HostFailure { failure }
}

impl Host {
  fn new() -> Self {
    Self {
      open: HashMap::new(),
      auth: Arc::new(Mutex::new(AuthState::default())),
      clock: 0,
    }
  }

  fn next_clock(&mut self) -> u64 {
    self.clock += 1;
    self.clock
  }

  fn close_key(&mut self, key: &str) {
    self.open.remove(key);
  }

  fn close_path(&mut self, database_path: &str) {
    for mode in ["read", "write"] {
      self.close_key(&format!("{mode}:{database_path}"));
    }
  }

  fn evict_oldest(&mut self) {
    while self.open.len() >= MAX_OPEN_DATABASES {
      let oldest = self
        .open
        .iter()
        .min_by_key(|(_, entry)| entry.last_used)
        .map(|(key, _)| key.clone());
      match oldest {
        Some(key) => self.close_key(&key),
        None => return,
      }
    }
  }

  fn check_schema_version(connection: &Connection, mode: &str) -> HostResult<()> {
    let version: i64 = connection
      .query_row("PRAGMA user_version", [], |row| row.get(0))
      .map_err(|error| HostFailure::new("sqlite", error_message(&error), error_code(&error)))?;
    if version > SCHEMA_VERSION {
      return Err(HostFailure::new(
        "newer-schema",
        format!(
          "A newer version of OpenBot made the shared tables file (schema {version}; this version reads {SCHEMA_VERSION}). Nothing was read or changed. Install the newer version of OpenBot to use the shared tables."
        ),
        None,
      ));
    }
    if mode == "write" && version < SCHEMA_VERSION {
      connection
        .execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))
        .map_err(|error| HostFailure::new("sqlite", error_message(&error), error_code(&error)))?;
    }
    Ok(())
  }

  fn open_database(&mut self, request: &StatementRequest) -> HostResult<()> {
    let key = format!("{}:{}", request.mode, request.database_path);
    let clock = self.next_clock();
    if let Some(cached) = self.open.get_mut(&key) {
      cached.last_used = clock;
      return Ok(());
    }
    if !request.provision && !Path::new(&request.database_path).exists() {
      let name = Path::new(&request.database_path).file_name().and_then(|value| value.to_str()).unwrap_or("database");
      return Err(HostFailure::new(
        "missing",
        format!("{name} does not exist yet. Write something to it first."),
        None,
      ));
    }

    let read_only = request.mode == "read";
    let flags = if read_only {
      OpenFlags::SQLITE_OPEN_READ_ONLY
    } else {
      OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
    };
    let connection = Connection::open_with_flags(&request.database_path, flags)
      .map_err(|error| HostFailure::new("sqlite", error_message(&error), error_code(&error)))?;
    let setup = (|| -> HostResult<()> {
      connection
        .busy_timeout(Duration::from_millis(request.limits.busy_timeout_ms))
        .map_err(|error| HostFailure::new("sqlite", error_message(&error), error_code(&error)))?;
      connection
        .execute_batch("PRAGMA foreign_keys = ON")
        .map_err(|error| HostFailure::new("sqlite", error_message(&error), error_code(&error)))?;
      connection
        .set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DQS_DML, false)
        .map_err(|error| HostFailure::new("sqlite", error_message(&error), error_code(&error)))?;
      connection
        .set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DQS_DDL, false)
        .map_err(|error| HostFailure::new("sqlite", error_message(&error), error_code(&error)))?;
      Self::check_schema_version(&connection, &request.mode)?;
      connection
        .execute_batch("PRAGMA trusted_schema = OFF")
        .map_err(|error| HostFailure::new("sqlite", error_message(&error), error_code(&error)))?;
      connection
        .execute_batch(&format!("PRAGMA max_page_count = {}", request.limits.max_page_count))
        .map_err(|error| HostFailure::new("sqlite", error_message(&error), error_code(&error)))?;
      openbot_sql::install_deadline(&connection, Duration::from_secs(5));
      let auth = self.auth.clone();
      connection.authorizer(Some(move |context: AuthContext<'_>| {
        let state = auth.lock().expect("auth state");
        authorize(context, &state)
      }));
      Ok(())
    })();
    setup?;

    self.evict_oldest();
    self.open.insert(
      key,
      OpenDatabase {
        connection,
        last_used: clock,
      },
    );
    Ok(())
  }

  fn connection(&self, request: &StatementRequest) -> &Connection {
    let key = format!("{}:{}", request.mode, request.database_path);
    &self.open.get(&key).expect("open database").connection
  }
}

fn sql_parameters(parameters: &[Parameter]) -> Vec<rusqlite::types::Value> {
    parameters
        .iter()
        .map(|parameter| match parameter {
            Parameter::Null => rusqlite::types::Value::Null,
            Parameter::Text(text) => rusqlite::types::Value::Text(text.clone()),
            Parameter::Number(number) => {
                if number.fract() == 0.0 && *number >= -9_007_199_254_740_991.0 && *number <= 9_007_199_254_740_991.0 {
                    rusqlite::types::Value::Integer(*number as i64)
                } else {
                    rusqlite::types::Value::Real(*number)
                }
            }
        })
        .collect()
}

fn cell(value: ValueRef<'_>, max_chars: usize) -> Cell {
    match value {
        ValueRef::Null => Cell::Null,
        ValueRef::Integer(number) => {
            if number.abs() <= 9_007_199_254_740_991 {
                Cell::Number(Number::from(number))
            } else {
                Cell::Text(number.to_string())
            }
        }
        ValueRef::Real(number) => Number::from_f64(number).map_or(Cell::Null, Cell::Number),
        ValueRef::Text(bytes) => {
            let text = String::from_utf8_lossy(bytes);
            if text.chars().count() > max_chars {
                let cut: String = text.chars().take(max_chars).collect();
                Cell::Text(format!("{cut}…"))
            } else {
                Cell::Text(text.into_owned())
            }
        }
        ValueRef::Blob(bytes) => Cell::Blob {
            blob_bytes: bytes.len(),
        },
    }
}

fn read_rows(
    connection: &Connection,
    request: &StatementRequest,
) -> HostResult<Rows> {
    let mut statement = connection
        .prepare(&request.sql)
        .map_err(|error| to_host_failure(&error, request))?;
    let columns: Vec<String> = statement.column_names().iter().map(|name| (*name).to_string()).collect();
    let values = sql_parameters(&request.parameters);
    let mut rows = statement
        .query(params_from_iter(values.iter()))
        .map_err(|error| to_host_failure(&error, request))?;
    let mut out: Vec<Vec<Cell>> = Vec::new();
    let mut bytes = 0usize;
    let mut truncated = false;
    loop {
        let row = rows.next().map_err(|error| to_host_failure(&error, request))?;
        let Some(row) = row else { break };
        if out.len() >= request.limits.max_rows || bytes >= request.limits.max_result_bytes {
            truncated = true;
            break;
        }
        let mut cells = Vec::with_capacity(columns.len());
        for index in 0..columns.len() {
            let value = row.get_ref(index).map_err(|error| to_host_failure(&error, request))?;
            cells.push(cell(value, request.limits.max_cell_chars));
        }
        bytes += serde_json::to_string(&cells).map(|text| text.len()).unwrap_or(0);
        out.push(cells);
    }
    Ok(Rows {
        columns,
        rows: out,
        truncated,
        changes: 0,
        last_insert_rowid: None,
    })
}

fn run_statement(connection: &Connection, request: &StatementRequest) -> HostResult<Rows> {
    let mut statement = connection
        .prepare(&request.sql)
        .map_err(|error| to_host_failure(&error, request))?;
    let values = sql_parameters(&request.parameters);
    let changes = statement
        .execute(params_from_iter(values.iter()))
        .map_err(|error| to_host_failure(&error, request))?;
    Ok(Rows {
        columns: Vec::new(),
        rows: Vec::new(),
        truncated: false,
        changes: changes as u64,
        last_insert_rowid: Some(connection.last_insert_rowid()),
    })
}

fn roll_back_hot_journal(host: &mut Host, request: &StatementRequest) -> HostResult<()> {
    let write_request = StatementRequest {
        id: request.id,
        database_path: request.database_path.clone(),
        mode: "write".to_string(),
        provision: request.provision,
        protected_tables: request.protected_tables.clone(),
        sql: request.sql.clone(),
        parameters: Vec::new(),
        limits: Limits {
            max_rows: request.limits.max_rows,
            max_result_bytes: request.limits.max_result_bytes,
            max_cell_chars: request.limits.max_cell_chars,
            max_page_count: request.limits.max_page_count,
            busy_timeout_ms: request.limits.busy_timeout_ms,
        },
    };
    host.open_database(&write_request)?;
    let connection = host.connection(&write_request);
    connection
        .query_row("SELECT 1 FROM sqlite_master LIMIT 1", [], |_| Ok(()))
        .map_err(|error| to_host_failure(&error, request))?;
    Ok(())
}

fn reopen_writable(host: &mut Host, request: &StatementRequest) -> HostResult<()> {
    host.close_path(&request.database_path);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let folder = Path::new(&request.database_path).parent().map(|path| path.to_path_buf());
        if let Some(folder) = folder
            && let Ok(metadata) = std::fs::metadata(&folder)
        {
            let mode = metadata.permissions().mode();
            if mode & 0o700 != 0o700 {
                let _ = std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode | 0o700));
            }
        }
        let mut files: Vec<String> = vec![request.database_path.clone()];
        for suffix in ["-journal", "-wal", "-shm"] {
            files.push(format!("{}{suffix}", request.database_path));
        }
        for path in files {
            if let Ok(metadata) = std::fs::metadata(&path) {
                let mode = metadata.permissions().mode();
                if mode & 0o777 != 0o600 {
                    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
                }
            }
        }
    }
    host.open_database(request)
}

fn check_integrity(database_path: &str) -> HostResult<Rows> {
    let connection = Connection::open_with_flags(database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| HostFailure::new("sqlite", error_message(&error), error_code(&error)))?;
    let result = (|| -> HostResult<Rows> {
        connection
            .busy_timeout(Duration::from_millis(5_000))
            .map_err(|error| HostFailure::new("sqlite", error_message(&error), error_code(&error)))?;
        openbot_sql::install_deadline(&connection, Duration::from_secs(5));
        let mut statement = connection
            .prepare("PRAGMA quick_check(20)")
            .map_err(|error| HostFailure::new("sqlite", error_message(&error), error_code(&error)))?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|error| HostFailure::new("sqlite", error_message(&error), error_code(&error)))?
            .collect::<Result<Vec<String>, _>>()
            .map_err(|error| HostFailure::new("sqlite", error_message(&error), error_code(&error)))?;
        Ok(Rows {
            columns: vec!["quick_check".to_string()],
            rows: rows.into_iter().map(|text| vec![Cell::Text(text)]).collect(),
            truncated: false,
            changes: 0,
            last_insert_rowid: None,
        })
    })();
    match result {
        Ok(rows) => Ok(rows),
        Err(mut failure) => {
            failure.failure = redact(failure.failure, database_path);
            Err(failure)
        }
    }
}

impl Host {
    fn statement(&mut self, request: StatementRequest, auth: AuthState) -> HostResult<Rows> {
        {
            let mut state = self.auth.lock().expect("auth state");
            *state = auth;
        }
        self.open_database(&request)?;
        let run = |host: &mut Host| -> HostResult<Rows> {
            let connection = host.connection(&request);
            if request.mode == "read" {
                read_rows(connection, &request)
            } else {
                run_statement(connection, &request)
            }
        };
        match run(self) {
            Ok(rows) => Ok(rows),
            Err(failure) => {
                let code = failure.failure.sqlite_code;
                if request.mode == "read" && code == Some(SQLITE_READONLY_ROLLBACK) {
                    roll_back_hot_journal(self, &request)?;
                    return run(self);
                }
                if request.mode == "write" && code.is_some_and(|value| value & 0xff == SQLITE_READONLY) {
                    reopen_writable(self, &request)?;
                    return run(self);
                }
                Err(failure)
            }
        }
    }
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut host = Host::new();
    println!("{{\"kind\":\"ready\"}}");
    let _ = stdout.lock().flush();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Request>(&line) else {
            continue;
        };
        let answer = match request {
            Request::Statement(statement) => {
                let auth = AuthState {
                    provisioning: statement.provision,
                    protected: statement.protected_tables.iter().map(|table| table.to_ascii_lowercase()).collect(),
                };
                let id = statement.id;
                match host.statement(statement, auth) {
                    Ok(result) => Answer {
                        id,
                        ok: true,
                        result: Some(result),
                        failure: None,
                    },
                    Err(failure) => Answer {
                        id,
                        ok: false,
                        result: None,
                        failure: Some(failure.failure),
                    },
                }
            }
            Request::Close(close) => {
                host.close_path(&close.database_path);
                Answer {
                    id: close.id,
                    ok: true,
                    result: Some(Rows {
                        columns: Vec::new(),
                        rows: Vec::new(),
                        truncated: false,
                        changes: 0,
                        last_insert_rowid: None,
                    }),
                    failure: None,
                }
            }
            Request::IntegrityCheck(check) => {
                let id = check.id;
                match check_integrity(&check.database_path) {
                    Ok(result) => Answer {
                        id,
                        ok: true,
                        result: Some(result),
                        failure: None,
                    },
                    Err(failure) => Answer {
                        id,
                        ok: false,
                        result: None,
                        failure: Some(failure.failure),
                    },
                }
            }
        };
        let mut out = stdout.lock();
        let _ = writeln!(out, "{}", serde_json::to_string(&answer).expect("answer"));
        let _ = out.flush();
    }
}
