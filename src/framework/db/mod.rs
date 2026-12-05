//! The database layer (docs/framework.md, 4): a `Driver` per database hides how SQLite and
//! PostgreSQL differ, and `Database` on top of it versions the tables of each part and offers
//! transactions to those that want them. The parts above write one SQL text for both databases,
//! with `$1`-style parameters and the syntax both accept.

mod postgres;
mod sqlite;

use std::fmt;
use std::thread;
use std::time::Duration;

use serde_json::Value;

pub use postgres::PostgresDriver;
pub use sqlite::SqliteDriver;

/// A value passed to or read from the database.
#[derive(Debug, Clone, PartialEq)]
pub enum DbValue {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Bytes(Vec<u8>),
    Json(Value),
}

impl From<i64> for DbValue {
    fn from(value: i64) -> Self {
        DbValue::Int(value)
    }
}

impl From<u64> for DbValue {
    fn from(value: u64) -> Self {
        DbValue::Int(i64::try_from(value).unwrap_or(i64::MAX))
    }
}

impl From<u32> for DbValue {
    fn from(value: u32) -> Self {
        DbValue::Int(i64::from(value))
    }
}

impl From<bool> for DbValue {
    fn from(value: bool) -> Self {
        DbValue::Int(i64::from(value))
    }
}

impl From<f64> for DbValue {
    fn from(value: f64) -> Self {
        DbValue::Real(value)
    }
}

impl From<&str> for DbValue {
    fn from(value: &str) -> Self {
        DbValue::Text(value.to_owned())
    }
}

impl From<String> for DbValue {
    fn from(value: String) -> Self {
        DbValue::Text(value)
    }
}

impl From<&String> for DbValue {
    fn from(value: &String) -> Self {
        DbValue::Text(value.clone())
    }
}

impl From<&[u8]> for DbValue {
    fn from(value: &[u8]) -> Self {
        DbValue::Bytes(value.to_vec())
    }
}

impl From<Vec<u8>> for DbValue {
    fn from(value: Vec<u8>) -> Self {
        DbValue::Bytes(value)
    }
}

impl From<Value> for DbValue {
    fn from(value: Value) -> Self {
        DbValue::Json(value)
    }
}

impl<T: Into<DbValue>> From<Option<T>> for DbValue {
    fn from(value: Option<T>) -> Self {
        value.map_or(DbValue::Null, Into::into)
    }
}

/// One row of a result, its values in the order of the selected columns.
#[derive(Debug, Clone, PartialEq)]
pub struct Row(pub Vec<DbValue>);

impl Row {
    fn at(&self, index: usize) -> DbResult<&DbValue> {
        self.0
            .get(index)
            .ok_or_else(|| DbError::other(format!("the row has no column {index}")))
    }

    pub fn opt_int(&self, index: usize) -> DbResult<Option<i64>> {
        match self.at(index)? {
            DbValue::Null => Ok(None),
            DbValue::Int(value) => Ok(Some(*value)),
            other => Err(DbError::other(format!(
                "column {index} is not an integer: {other:?}"
            ))),
        }
    }

    pub fn int(&self, index: usize) -> DbResult<i64> {
        self.opt_int(index)?
            .ok_or_else(|| DbError::other(format!("column {index} is null")))
    }

    pub fn opt_text(&self, index: usize) -> DbResult<Option<String>> {
        match self.at(index)? {
            DbValue::Null => Ok(None),
            DbValue::Text(value) => Ok(Some(value.clone())),
            DbValue::Json(value) => Ok(Some(value.to_string())),
            other => Err(DbError::other(format!(
                "column {index} is not text: {other:?}"
            ))),
        }
    }

    pub fn text(&self, index: usize) -> DbResult<String> {
        self.opt_text(index)?
            .ok_or_else(|| DbError::other(format!("column {index} is null")))
    }

    pub fn opt_bytes(&self, index: usize) -> DbResult<Option<Vec<u8>>> {
        match self.at(index)? {
            DbValue::Null => Ok(None),
            DbValue::Bytes(value) => Ok(Some(value.clone())),
            other => Err(DbError::other(format!(
                "column {index} is not bytes: {other:?}"
            ))),
        }
    }

    /// A JSON column: a JSON value from PostgreSQL, a JSON text from SQLite. Null reads as null.
    pub fn json(&self, index: usize) -> DbResult<Value> {
        match self.at(index)? {
            DbValue::Null => Ok(Value::Null),
            DbValue::Json(value) => Ok(value.clone()),
            DbValue::Text(text) => serde_json::from_str(text)
                .map_err(|error| DbError::other(format!("column {index} is not JSON: {error}"))),
            other => Err(DbError::other(format!(
                "column {index} is not JSON: {other:?}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbErrorKind {
    /// The other side is busy; trying again may succeed.
    Busy,
    /// A unique constraint was hit.
    Conflict,
    /// The database cannot be reached or opened.
    Unavailable,
    /// The tables are of a newer version than this program knows.
    TooNew,
    /// Something needed (an extension, a table) is not there.
    Missing,
    /// The driver does not offer the operation.
    Unsupported,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbError {
    pub kind: DbErrorKind,
    pub message: String,
}

impl DbError {
    pub fn new(kind: DbErrorKind, message: impl Into<String>) -> Self {
        DbError {
            kind,
            message: message.into(),
        }
    }

    pub fn other(message: impl Into<String>) -> Self {
        DbError::new(DbErrorKind::Other, message)
    }
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for DbError {}

pub type DbResult<T> = Result<T, DbError>;

/// What `insert_many` does with a row that hits a unique constraint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnConflict {
    Fail,
    Ignore,
}

/// A notice sent with `notify`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub channel: String,
    pub payload: String,
}

pub trait Listener: Send {
    /// The next notice on the channels listened to, or `None` when none came within `timeout`.
    fn next(&mut self, timeout: Duration) -> DbResult<Option<Notice>>;
}

/// How the SQL of one database differs from the common text.
pub trait Dialect: Send + Sync {
    fn name(&self) -> &'static str;
    /// The column type; `Serial` includes the primary key.
    fn column_type(&self, ty: ColumnType) -> &'static str;
    /// The most parameters one statement may have.
    fn max_params(&self) -> usize;
}

pub trait Driver: Send + Sync {
    fn dialect(&self) -> &dyn Dialect;
    fn execute(&self, sql: &str, params: &[DbValue]) -> DbResult<u64>;
    fn query(
        &self,
        sql: &str,
        params: &[DbValue],
        each: &mut dyn FnMut(Row) -> DbResult<()>,
    ) -> DbResult<()>;

    /// Inserts rows; a driver may do it faster than one statement each.
    fn insert_many(
        &self,
        table: &str,
        columns: &[&str],
        rows: &[Vec<DbValue>],
        conflict: OnConflict,
    ) -> DbResult<u64> {
        let mut total = 0;
        for (sql, params) in insert_statements(self.dialect(), table, columns, rows, conflict) {
            total += self.execute(&sql, &params)?;
        }
        Ok(total)
    }

    fn notify(&self, channel: &str, payload: &str) -> DbResult<()>;
    fn listen(&self, channels: &[&str]) -> DbResult<Box<dyn Listener>>;
    fn has_extension(&self, name: &str) -> DbResult<bool>;

    /// Transactions, for the drivers that offer them. The framework does not rely on them.
    fn transactions(&self) -> Option<&dyn Transactional> {
        None
    }
}

pub trait Transactional {
    fn begin(&self) -> DbResult<Box<dyn Transaction + '_>>;
}

/// An open transaction. Dropping it without `commit` rolls it back. While it is open, use it and
/// not the database it came from: the database waits for it.
pub trait Transaction {
    fn execute(&self, sql: &str, params: &[DbValue]) -> DbResult<u64>;
    fn query(
        &self,
        sql: &str,
        params: &[DbValue],
        each: &mut dyn FnMut(Row) -> DbResult<()>,
    ) -> DbResult<()>;
    fn commit(self: Box<Self>) -> DbResult<()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnType {
    Int,
    Real,
    Text,
    Bytes,
    Json,
    /// An integer the database numbers, and the primary key.
    Serial,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub ty: ColumnType,
    pub nullable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableDef {
    pub name: String,
    pub columns: Vec<Column>,
    pub primary_key: Vec<String>,
    pub unique: Vec<Vec<String>>,
}

impl TableDef {
    pub fn new(name: &str) -> Self {
        TableDef {
            name: name.to_owned(),
            columns: Vec::new(),
            primary_key: Vec::new(),
            unique: Vec::new(),
        }
    }

    pub fn column(mut self, name: &str, ty: ColumnType) -> Self {
        self.columns.push(Column {
            name: name.to_owned(),
            ty,
            nullable: false,
        });
        self
    }

    pub fn nullable(mut self, name: &str, ty: ColumnType) -> Self {
        self.columns.push(Column {
            name: name.to_owned(),
            ty,
            nullable: true,
        });
        self
    }

    pub fn primary_key(mut self, columns: &[&str]) -> Self {
        self.primary_key = columns.iter().map(|&column| column.to_owned()).collect();
        self
    }

    pub fn unique(mut self, columns: &[&str]) -> Self {
        self.unique
            .push(columns.iter().map(|&column| column.to_owned()).collect());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    CreateTable(TableDef),
    CreateIndex {
        table: String,
        columns: Vec<String>,
        unique: bool,
    },
}

impl Change {
    pub fn index(table: &str, columns: &[&str]) -> Self {
        Change::CreateIndex {
            table: table.to_owned(),
            columns: columns.iter().map(|&column| column.to_owned()).collect(),
            unique: false,
        }
    }
}

/// The changes that bring one part's tables to `version`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Migration {
    pub version: u32,
    pub changes: Vec<Change>,
}

/// The front of the database layer.
pub struct Database {
    driver: Box<dyn Driver>,
}

const RETRIES: u32 = 5;

impl Database {
    pub fn new(driver: Box<dyn Driver>) -> Self {
        Database { driver }
    }

    pub fn driver(&self) -> &dyn Driver {
        self.driver.as_ref()
    }

    pub fn dialect(&self) -> &dyn Dialect {
        self.driver.dialect()
    }

    pub fn execute(&self, sql: &str, params: &[DbValue]) -> DbResult<u64> {
        self.driver.execute(sql, params)
    }

    pub fn query(
        &self,
        sql: &str,
        params: &[DbValue],
        each: &mut dyn FnMut(Row) -> DbResult<()>,
    ) -> DbResult<()> {
        self.driver.query(sql, params, each)
    }

    pub fn rows(&self, sql: &str, params: &[DbValue]) -> DbResult<Vec<Row>> {
        let mut rows = Vec::new();
        self.driver.query(sql, params, &mut |row| {
            rows.push(row);
            Ok(())
        })?;
        Ok(rows)
    }

    pub fn row(&self, sql: &str, params: &[DbValue]) -> DbResult<Option<Row>> {
        Ok(self.rows(sql, params)?.into_iter().next())
    }

    pub fn insert_many(
        &self,
        table: &str,
        columns: &[&str],
        rows: &[Vec<DbValue>],
        conflict: OnConflict,
    ) -> DbResult<u64> {
        if rows.is_empty() {
            return Ok(0);
        }
        self.driver.insert_many(table, columns, rows, conflict)
    }

    pub fn notify(&self, channel: &str, payload: &str) -> DbResult<()> {
        self.driver.notify(channel, payload)
    }

    pub fn listen(&self, channels: &[&str]) -> DbResult<Box<dyn Listener>> {
        self.driver.listen(channels)
    }

    pub fn has_extension(&self, name: &str) -> DbResult<bool> {
        self.driver.has_extension(name)
    }

    /// Runs `work` in a transaction and commits it, trying again a few times while the database
    /// is busy. `Unsupported` when the driver offers no transactions.
    pub fn transaction<T>(
        &self,
        mut work: impl FnMut(&dyn Transaction) -> DbResult<T>,
    ) -> DbResult<T> {
        let Some(transactions) = self.driver.transactions() else {
            return Err(DbError::new(
                DbErrorKind::Unsupported,
                format!("{} offers no transactions", self.dialect().name()),
            ));
        };
        let mut attempt = 0;
        loop {
            attempt += 1;
            let result = transactions.begin().and_then(|transaction| {
                let value = work(transaction.as_ref())?;
                transaction.commit()?;
                Ok(value)
            });
            match result {
                Err(error) if error.kind == DbErrorKind::Busy && attempt < RETRIES => {
                    thread::sleep(Duration::from_millis(50 * u64::from(attempt)));
                }
                other => return other,
            }
        }
    }

    /// Brings the tables of `owner` to the newest of `migrations`, one transaction per migration.
    /// `TooNew` when the database already holds a newer version than any of them.
    pub fn migrate(&self, owner: &str, migrations: &[Migration]) -> DbResult<()> {
        let versions = TableDef::new("schema_versions")
            .column("owner", ColumnType::Text)
            .column("version", ColumnType::Int)
            .primary_key(&["owner"]);
        for sql in change_sql(self.dialect(), &Change::CreateTable(versions)) {
            self.execute(&sql, &[])?;
        }
        let current = self
            .row(
                "SELECT version FROM schema_versions WHERE owner = $1",
                &[owner.into()],
            )?
            .map(|row| row.int(0))
            .transpose()?
            .unwrap_or(0);
        let newest = migrations
            .iter()
            .map(|migration| i64::from(migration.version))
            .max()
            .unwrap_or(0);
        if current > newest {
            return Err(DbError::new(
                DbErrorKind::TooNew,
                format!(
                    "the tables of {owner} are at version {current}; this program knows up to {newest}"
                ),
            ));
        }
        let mut pending: Vec<&Migration> = migrations
            .iter()
            .filter(|migration| i64::from(migration.version) > current)
            .collect();
        pending.sort_by_key(|migration| migration.version);
        for migration in pending {
            let statements: Vec<String> = migration
                .changes
                .iter()
                .flat_map(|change| change_sql(self.dialect(), change))
                .collect();
            let record = "INSERT INTO schema_versions (owner, version) VALUES ($1, $2) \
                          ON CONFLICT (owner) DO UPDATE SET version = excluded.version";
            let params = [DbValue::from(owner), DbValue::from(migration.version)];
            if self.driver.transactions().is_some() {
                self.transaction(|transaction| {
                    for sql in &statements {
                        transaction.execute(sql, &[])?;
                    }
                    transaction.execute(record, &params)?;
                    Ok(())
                })?;
            } else {
                for sql in &statements {
                    self.execute(sql, &[])?;
                }
                self.execute(record, &params)?;
            }
        }
        Ok(())
    }
}

/// The statements of one change. Both are idempotent, so a change applied twice does no harm.
pub fn change_sql(dialect: &dyn Dialect, change: &Change) -> Vec<String> {
    match change {
        Change::CreateTable(table) => {
            let mut parts: Vec<String> = table
                .columns
                .iter()
                .map(|column| {
                    let null = if column.nullable || column.ty == ColumnType::Serial {
                        ""
                    } else {
                        " NOT NULL"
                    };
                    format!("{} {}{null}", column.name, dialect.column_type(column.ty))
                })
                .collect();
            if !table.primary_key.is_empty() {
                parts.push(format!("PRIMARY KEY ({})", table.primary_key.join(", ")));
            }
            for unique in &table.unique {
                parts.push(format!("UNIQUE ({})", unique.join(", ")));
            }
            vec![format!(
                "CREATE TABLE IF NOT EXISTS {} ({})",
                table.name,
                parts.join(", ")
            )]
        }
        Change::CreateIndex {
            table,
            columns,
            unique,
        } => {
            let name = format!("{table}_{}_index", columns.join("_"));
            let unique = if *unique { "UNIQUE " } else { "" };
            vec![format!(
                "CREATE {unique}INDEX IF NOT EXISTS {name} ON {table} ({})",
                columns.join(", ")
            )]
        }
    }
}

/// Multi-row `INSERT` statements for `rows`, each within the dialect's limit of parameters.
pub fn insert_statements(
    dialect: &dyn Dialect,
    table: &str,
    columns: &[&str],
    rows: &[Vec<DbValue>],
    conflict: OnConflict,
) -> Vec<(String, Vec<DbValue>)> {
    let width = columns.len().max(1);
    let per_statement = (dialect.max_params() / width).clamp(1, 500);
    let suffix = match conflict {
        OnConflict::Fail => "",
        OnConflict::Ignore => " ON CONFLICT DO NOTHING",
    };
    rows.chunks(per_statement)
        .map(|chunk| {
            let mut params = Vec::with_capacity(chunk.len() * width);
            let mut values = Vec::with_capacity(chunk.len());
            for row in chunk {
                let start = params.len();
                let holes: Vec<String> = (0..columns.len())
                    .map(|index| format!("${}", start + index + 1))
                    .collect();
                values.push(format!("({})", holes.join(", ")));
                params.extend(row.iter().cloned());
            }
            let sql = format!(
                "INSERT INTO {table} ({}) VALUES {}{suffix}",
                columns.join(", "),
                values.join(", ")
            );
            (sql, params)
        })
        .collect()
}

/// Whether `name` may be used as a channel or schema name without quoting.
pub(crate) fn plain_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_lowercase() || first == '_')
        && chars.all(|char| char.is_ascii_lowercase() || char.is_ascii_digit() || char == '_')
        && name.len() <= 63
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Plain;

    impl Dialect for Plain {
        fn name(&self) -> &'static str {
            "plain"
        }

        fn column_type(&self, ty: ColumnType) -> &'static str {
            match ty {
                ColumnType::Serial => "SERIAL PRIMARY KEY",
                _ => "T",
            }
        }

        fn max_params(&self) -> usize {
            4
        }
    }

    #[test]
    fn writes_a_table_and_its_index() {
        let table = TableDef::new("items")
            .column("id", ColumnType::Serial)
            .column("name", ColumnType::Text)
            .nullable("note", ColumnType::Text)
            .unique(&["name"]);
        assert_eq!(
            change_sql(&Plain, &Change::CreateTable(table)),
            [
                "CREATE TABLE IF NOT EXISTS items (id SERIAL PRIMARY KEY, name T NOT NULL, note T, UNIQUE (name))"
            ]
        );
        assert_eq!(
            change_sql(&Plain, &Change::index("items", &["name", "note"])),
            ["CREATE INDEX IF NOT EXISTS items_name_note_index ON items (name, note)"]
        );
    }

    #[test]
    fn splits_inserts_by_the_limit_of_parameters() {
        let rows: Vec<Vec<DbValue>> = (0..3)
            .map(|n| vec![DbValue::Int(n), DbValue::Int(n)])
            .collect();
        let statements = insert_statements(&Plain, "t", &["a", "b"], &rows, OnConflict::Ignore);
        assert_eq!(statements.len(), 2);
        assert_eq!(
            statements[0].0,
            "INSERT INTO t (a, b) VALUES ($1, $2), ($3, $4) ON CONFLICT DO NOTHING"
        );
        assert_eq!(
            statements[1].0,
            "INSERT INTO t (a, b) VALUES ($1, $2) ON CONFLICT DO NOTHING"
        );
        assert_eq!(statements[1].1, [DbValue::Int(2), DbValue::Int(2)]);
    }

    #[test]
    fn knows_plain_identifiers() {
        assert!(plain_identifier("my_docs"));
        assert!(!plain_identifier("My_docs"));
        assert!(!plain_identifier("1docs"));
        assert!(!plain_identifier("docs; drop"));
    }
}
