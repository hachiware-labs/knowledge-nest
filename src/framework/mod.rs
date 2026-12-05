//! The framework every stage runs on (docs/framework.md): a database layer that SQLite and
//! PostgreSQL sit behind, three stores on top of it (objects, snapshots, the run log), types for
//! snapshots, and an engine that runs planned steps of modules and records what each made.

pub mod db;
pub mod engine;
pub mod module;
pub mod objects;
pub mod runlog;
pub mod snapshots;
pub mod storage;
pub mod types;

#[cfg(test)]
mod conformance;

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use db::{DbError, DbErrorKind};

/// An object's ID, given by the object store. Callers do not read anything into it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ObjectId(pub String);

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A snapshot's ID, a serial number of the snapshot store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SnapshotId(pub i64);

impl fmt::Display for SnapshotId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A run's ID, a serial number of the run log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RunId(pub i64);

impl fmt::Display for RunId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "run-{}", self.0)
    }
}

/// A step's ID, a serial number of the run log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StepId(pub i64);

/// Milliseconds since 1970-01-01 UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Millis(pub i64);

impl Millis {
    pub fn now() -> Self {
        Millis(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_millis() as i64)
                .unwrap_or(0),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreErrorKind {
    Busy,
    Conflict,
    Unavailable,
    TooNew,
    Missing,
    Unsupported,
    /// The caller passed something the store does not take.
    Invalid,
    /// What the store holds cannot be read as it should.
    Corrupt,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    pub kind: StoreErrorKind,
    pub message: String,
}

impl StoreError {
    pub fn new(kind: StoreErrorKind, message: impl Into<String>) -> Self {
        StoreError {
            kind,
            message: message.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        StoreError::new(StoreErrorKind::Invalid, message)
    }

    pub fn corrupt(message: impl Into<String>) -> Self {
        StoreError::new(StoreErrorKind::Corrupt, message)
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for StoreError {}

impl From<DbError> for StoreError {
    fn from(error: DbError) -> Self {
        let kind = match error.kind {
            DbErrorKind::Busy => StoreErrorKind::Busy,
            DbErrorKind::Conflict => StoreErrorKind::Conflict,
            DbErrorKind::Unavailable => StoreErrorKind::Unavailable,
            DbErrorKind::TooNew => StoreErrorKind::TooNew,
            DbErrorKind::Missing => StoreErrorKind::Missing,
            DbErrorKind::Unsupported => StoreErrorKind::Unsupported,
            DbErrorKind::Other => StoreErrorKind::Other,
        };
        StoreError::new(kind, error.message)
    }
}

pub type StoreResult<T> = Result<T, StoreError>;

/// The hex BLAKE3 of `bytes`.
pub(crate) fn digest_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}
