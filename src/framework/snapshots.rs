//! The snapshot store (docs/framework.md, 7): a snapshot is a type and a list of items, the list
//! an object of the object store. The same type and list are one snapshot. Snapshots have no
//! parents; what made them is in the run log.

use std::sync::Arc;

use super::db::{Change, ColumnType, Database, DbValue, Migration, Row, TableDef};
use super::objects::ObjectStore;
use super::types::Type;
use super::{Millis, ObjectId, SnapshotId, StoreError, StoreResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub id: SnapshotId,
    pub ty: Type,
    pub list: ObjectId,
    pub count: u64,
    pub created_at: Millis,
}

pub trait SnapshotStore: Send + Sync {
    /// The snapshot of `ty` and `list`, and whether this call made it. `ty` must be concrete.
    fn create(&self, ty: &Type, list: &ObjectId, count: u64) -> StoreResult<(Snapshot, bool)>;
    fn get(&self, id: SnapshotId) -> StoreResult<Option<Snapshot>>;
    fn find(&self, ty: &Type, list: &ObjectId) -> StoreResult<Option<Snapshot>>;
    /// The snapshots of types named `name`, newest first.
    fn of_type(&self, name: &str, limit: usize) -> StoreResult<Vec<Snapshot>>;
}

/// Keeps a list of items as a JSON array of strings and returns its ID.
pub fn write_list(objects: &dyn ObjectStore, items: &[String]) -> StoreResult<ObjectId> {
    let bytes =
        serde_json::to_vec(items).map_err(|error| StoreError::invalid(error.to_string()))?;
    objects.put(&bytes)
}

/// The items of a snapshot's list.
pub fn read_list(objects: &dyn ObjectStore, list: &ObjectId) -> StoreResult<Vec<String>> {
    let bytes = objects
        .get(list)?
        .ok_or_else(|| StoreError::corrupt(format!("the list {list} is missing")))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| StoreError::corrupt(format!("the list {list}: {error}")))
}

pub struct DatabaseSnapshots {
    db: Arc<Database>,
}

fn migrations() -> Vec<Migration> {
    vec![Migration {
        version: 1,
        changes: vec![
            Change::CreateTable(
                TableDef::new("snapshots")
                    .column("id", ColumnType::Serial)
                    .column("type_name", ColumnType::Text)
                    .column("type", ColumnType::Text)
                    .column("list", ColumnType::Text)
                    .column("count", ColumnType::Int)
                    .column("created_at", ColumnType::Int)
                    .unique(&["type", "list"]),
            ),
            Change::index("snapshots", &["type_name"]),
        ],
    }]
}

const COLUMNS: &str = "id, type, list, count, created_at";

fn snapshot(row: &Row) -> StoreResult<Snapshot> {
    let text = row.text(1)?;
    Ok(Snapshot {
        id: SnapshotId(row.int(0)?),
        ty: Type::parse(&text).map_err(|error| StoreError::corrupt(error.to_string()))?,
        list: ObjectId(row.text(2)?),
        count: row.int(3)? as u64,
        created_at: Millis(row.int(4)?),
    })
}

impl DatabaseSnapshots {
    pub fn open(db: Arc<Database>) -> StoreResult<Self> {
        db.migrate("snapshots", &migrations())?;
        Ok(DatabaseSnapshots { db })
    }
}

impl SnapshotStore for DatabaseSnapshots {
    fn create(&self, ty: &Type, list: &ObjectId, count: u64) -> StoreResult<(Snapshot, bool)> {
        if !ty.is_concrete() {
            return Err(StoreError::invalid(format!(
                "a snapshot's type must be decided: {ty}"
            )));
        }
        let inserted = self.db.row(
            &format!(
                "INSERT INTO snapshots (type_name, type, list, count, created_at) VALUES ($1, $2, $3, $4, $5) \
                 ON CONFLICT DO NOTHING RETURNING {COLUMNS}"
            ),
            &[
                ty.name.as_str().into(),
                ty.canonical().into(),
                list.0.as_str().into(),
                DbValue::from(count),
                DbValue::Int(Millis::now().0),
            ],
        )?;
        if let Some(row) = inserted {
            return Ok((snapshot(&row)?, true));
        }
        let found = self
            .find(ty, list)?
            .ok_or_else(|| StoreError::corrupt("a snapshot vanished while it was being made"))?;
        Ok((found, false))
    }

    fn get(&self, id: SnapshotId) -> StoreResult<Option<Snapshot>> {
        self.db
            .row(
                &format!("SELECT {COLUMNS} FROM snapshots WHERE id = $1"),
                &[DbValue::Int(id.0)],
            )?
            .map(|row| snapshot(&row))
            .transpose()
    }

    fn find(&self, ty: &Type, list: &ObjectId) -> StoreResult<Option<Snapshot>> {
        self.db
            .row(
                &format!("SELECT {COLUMNS} FROM snapshots WHERE type = $1 AND list = $2"),
                &[ty.canonical().into(), list.0.as_str().into()],
            )?
            .map(|row| snapshot(&row))
            .transpose()
    }

    fn of_type(&self, name: &str, limit: usize) -> StoreResult<Vec<Snapshot>> {
        self.db
            .rows(
                &format!(
                    "SELECT {COLUMNS} FROM snapshots WHERE type_name = $1 ORDER BY id DESC LIMIT $2"
                ),
                &[name.into(), DbValue::from(limit as u64)],
            )?
            .iter()
            .map(snapshot)
            .collect()
    }
}
