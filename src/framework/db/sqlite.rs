//! The SQLite driver: one file, WAL, one connection behind a lock. `notify` writes a row to a
//! table of its own and `listen` reads that table from a connection of its own.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{Connection, ErrorCode, OpenFlags, params_from_iter};

use super::{
    ColumnType, DbError, DbErrorKind, DbResult, DbValue, Dialect, Driver, Listener, Notice,
    OnConflict, Row, Transaction, Transactional, insert_statements,
};

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long notices are kept for listeners that fall behind.
const NOTICE_LIFETIME_MS: i64 = 60 * 60 * 1000;

pub struct SqliteDriver {
    connection: Mutex<Connection>,
    /// The file, for the connections of listeners; `None` in memory.
    path: Option<PathBuf>,
}

struct SqliteDialect;

impl Dialect for SqliteDialect {
    fn name(&self) -> &'static str {
        "sqlite"
    }

    fn column_type(&self, ty: ColumnType) -> &'static str {
        match ty {
            ColumnType::Int => "INTEGER",
            ColumnType::Real => "REAL",
            ColumnType::Text | ColumnType::Json => "TEXT",
            ColumnType::Bytes => "BLOB",
            ColumnType::Serial => "INTEGER PRIMARY KEY AUTOINCREMENT",
        }
    }

    fn max_params(&self) -> usize {
        32_766
    }
}

impl SqliteDriver {
    /// Opens or creates the database file, and the folder it is in.
    pub fn open(path: &Path) -> DbResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                DbError::new(
                    DbErrorKind::Unavailable,
                    format!("{}: {error}", parent.display()),
                )
            })?;
        }
        let connection = Connection::open(path).map_err(error)?;
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(error)?;
        Self::prepare(connection, Some(path.to_path_buf()))
    }

    /// A database in memory, for tests. It has no listeners.
    pub fn open_in_memory() -> DbResult<Self> {
        Self::prepare(Connection::open_in_memory().map_err(error)?, None)
    }

    fn prepare(connection: Connection, path: Option<PathBuf>) -> DbResult<Self> {
        connection.busy_timeout(BUSY_TIMEOUT).map_err(error)?;
        connection
            .pragma_update(None, "synchronous", "NORMAL")
            .map_err(error)?;
        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS notices (id INTEGER PRIMARY KEY AUTOINCREMENT, \
                 channel TEXT NOT NULL, payload TEXT NOT NULL, noticed_at INTEGER NOT NULL)",
            )
            .map_err(error)?;
        Ok(SqliteDriver {
            connection: Mutex::new(connection),
            path,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Driver for SqliteDriver {
    fn dialect(&self) -> &dyn Dialect {
        &SqliteDialect
    }

    fn execute(&self, sql: &str, params: &[DbValue]) -> DbResult<u64> {
        execute(&self.lock(), sql, params)
    }

    fn query(
        &self,
        sql: &str,
        params: &[DbValue],
        each: &mut dyn FnMut(Row) -> DbResult<()>,
    ) -> DbResult<()> {
        query(&self.lock(), sql, params, each)
    }

    /// All the rows in one transaction, which SQLite writes much faster than one each.
    fn insert_many(
        &self,
        table: &str,
        columns: &[&str],
        rows: &[Vec<DbValue>],
        conflict: OnConflict,
    ) -> DbResult<u64> {
        let connection = self.lock();
        connection.execute_batch("BEGIN IMMEDIATE").map_err(error)?;
        let result = (|| {
            let mut total = 0;
            for (sql, params) in insert_statements(&SqliteDialect, table, columns, rows, conflict) {
                total += execute(&connection, &sql, &params)?;
            }
            Ok(total)
        })();
        match result {
            Ok(total) => {
                connection.execute_batch("COMMIT").map_err(error)?;
                Ok(total)
            }
            Err(failure) => {
                let _ = connection.execute_batch("ROLLBACK");
                Err(failure)
            }
        }
    }

    fn notify(&self, channel: &str, payload: &str) -> DbResult<()> {
        let now = now_ms();
        let connection = self.lock();
        execute(
            &connection,
            "INSERT INTO notices (channel, payload, noticed_at) VALUES ($1, $2, $3)",
            &[channel.into(), payload.into(), DbValue::Int(now)],
        )?;
        execute(
            &connection,
            "DELETE FROM notices WHERE noticed_at < $1",
            &[DbValue::Int(now - NOTICE_LIFETIME_MS)],
        )?;
        Ok(())
    }

    fn listen(&self, channels: &[&str]) -> DbResult<Box<dyn Listener>> {
        let Some(path) = &self.path else {
            return Err(DbError::new(
                DbErrorKind::Unsupported,
                "a database in memory has no listeners",
            ));
        };
        let connection =
            Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(error)?;
        connection.busy_timeout(BUSY_TIMEOUT).map_err(error)?;
        let mut after = 0;
        query(
            &connection,
            "SELECT COALESCE(MAX(id), 0) FROM notices",
            &[],
            &mut |row| {
                after = row.int(0)?;
                Ok(())
            },
        )?;
        Ok(Box::new(SqliteListener {
            connection,
            channels: channels.iter().map(|&channel| channel.to_owned()).collect(),
            after,
        }))
    }

    fn has_extension(&self, _name: &str) -> DbResult<bool> {
        Ok(false)
    }

    fn transactions(&self) -> Option<&dyn Transactional> {
        Some(self)
    }
}

impl Transactional for SqliteDriver {
    fn begin(&self) -> DbResult<Box<dyn Transaction + '_>> {
        let connection = self.lock();
        connection.execute_batch("BEGIN IMMEDIATE").map_err(error)?;
        Ok(Box::new(SqliteTransaction {
            connection,
            open: true,
        }))
    }
}

struct SqliteTransaction<'a> {
    connection: MutexGuard<'a, Connection>,
    open: bool,
}

impl Transaction for SqliteTransaction<'_> {
    fn execute(&self, sql: &str, params: &[DbValue]) -> DbResult<u64> {
        execute(&self.connection, sql, params)
    }

    fn query(
        &self,
        sql: &str,
        params: &[DbValue],
        each: &mut dyn FnMut(Row) -> DbResult<()>,
    ) -> DbResult<()> {
        query(&self.connection, sql, params, each)
    }

    fn commit(mut self: Box<Self>) -> DbResult<()> {
        self.open = false;
        self.connection.execute_batch("COMMIT").map_err(error)
    }
}

impl Drop for SqliteTransaction<'_> {
    fn drop(&mut self) {
        if self.open {
            let _ = self.connection.execute_batch("ROLLBACK");
        }
    }
}

struct SqliteListener {
    connection: Connection,
    channels: Vec<String>,
    after: i64,
}

const POLL: Duration = Duration::from_millis(100);

impl Listener for SqliteListener {
    fn next(&mut self, timeout: Duration) -> DbResult<Option<Notice>> {
        let deadline = Instant::now() + timeout;
        loop {
            let mut found = None;
            query(
                &self.connection,
                "SELECT id, channel, payload FROM notices WHERE id > $1 ORDER BY id",
                &[DbValue::Int(self.after)],
                &mut |row| {
                    if found.is_none() {
                        let id = row.int(0)?;
                        self.after = id;
                        let channel = row.text(1)?;
                        if self.channels.contains(&channel) {
                            found = Some(Notice {
                                channel,
                                payload: row.text(2)?,
                            });
                        }
                    }
                    Ok(())
                },
            )?;
            if found.is_some() {
                return Ok(found);
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(None);
            }
            thread::sleep(POLL.min(deadline - now));
        }
    }
}

fn execute(connection: &Connection, sql: &str, params: &[DbValue]) -> DbResult<u64> {
    let mut statement = connection.prepare(&translate(sql)).map_err(error)?;
    let changed = statement
        .execute(params_from_iter(params.iter().map(bind)))
        .map_err(error)?;
    Ok(changed as u64)
}

fn query(
    connection: &Connection,
    sql: &str,
    params: &[DbValue],
    each: &mut dyn FnMut(Row) -> DbResult<()>,
) -> DbResult<()> {
    let mut statement = connection.prepare(&translate(sql)).map_err(error)?;
    let width = statement.column_count();
    let mut rows = statement
        .query(params_from_iter(params.iter().map(bind)))
        .map_err(error)?;
    while let Some(row) = rows.next().map_err(error)? {
        let mut values = Vec::with_capacity(width);
        for index in 0..width {
            values.push(read(row.get_ref(index).map_err(error)?));
        }
        each(Row(values))?;
    }
    Ok(())
}

/// `$1` to `?1`, outside quoted strings and names.
fn translate(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut quote: Option<char> = None;
    let mut chars = sql.chars().peekable();
    while let Some(char) = chars.next() {
        match quote {
            Some(open) => {
                if char == open {
                    quote = None;
                }
                out.push(char);
            }
            None => match char {
                '\'' | '"' => {
                    quote = Some(char);
                    out.push(char);
                }
                '$' if chars.peek().is_some_and(char::is_ascii_digit) => out.push('?'),
                _ => out.push(char),
            },
        }
    }
    out
}

fn bind(value: &DbValue) -> SqlValue {
    match value {
        DbValue::Null => SqlValue::Null,
        DbValue::Int(value) => SqlValue::Integer(*value),
        DbValue::Real(value) => SqlValue::Real(*value),
        DbValue::Text(value) => SqlValue::Text(value.clone()),
        DbValue::Bytes(value) => SqlValue::Blob(value.clone()),
        DbValue::Json(value) => SqlValue::Text(value.to_string()),
    }
}

fn read(value: ValueRef<'_>) -> DbValue {
    match value {
        ValueRef::Null => DbValue::Null,
        ValueRef::Integer(value) => DbValue::Int(value),
        ValueRef::Real(value) => DbValue::Real(value),
        ValueRef::Text(value) => DbValue::Text(String::from_utf8_lossy(value).into_owned()),
        ValueRef::Blob(value) => DbValue::Bytes(value.to_vec()),
    }
}

const SQLITE_CONSTRAINT_PRIMARYKEY: i32 = 1555;
const SQLITE_CONSTRAINT_UNIQUE: i32 = 2067;

fn error(failure: rusqlite::Error) -> DbError {
    let kind = match &failure {
        rusqlite::Error::SqliteFailure(code, _) => match code.code {
            ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => DbErrorKind::Busy,
            ErrorCode::ConstraintViolation
                if matches!(
                    code.extended_code,
                    SQLITE_CONSTRAINT_PRIMARYKEY | SQLITE_CONSTRAINT_UNIQUE
                ) =>
            {
                DbErrorKind::Conflict
            }
            ErrorCode::CannotOpen | ErrorCode::NotADatabase => DbErrorKind::Unavailable,
            _ => DbErrorKind::Other,
        },
        _ => DbErrorKind::Other,
    };
    DbError::new(kind, failure.to_string())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::translate;

    #[test]
    fn translates_parameters_outside_quotes() {
        assert_eq!(
            translate("SELECT $1, '$2', \"$3\", $10"),
            "SELECT ?1, '$2', \"$3\", ?10"
        );
        assert_eq!(translate("SELECT $x"), "SELECT $x");
    }
}
