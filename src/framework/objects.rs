//! The object store (docs/framework.md, 5): bytes in, an ID out. The same bytes put twice get the
//! same ID. What the bytes are is for the callers to know.

use std::sync::Arc;

use super::db::{Change, ColumnType, Database, DbValue, Migration, TableDef};
use super::{Millis, ObjectId, StoreResult};

pub trait ObjectStore: Send + Sync {
    /// Keeps `bytes` and returns their ID; the ID they already have when kept before.
    fn put(&self, bytes: &[u8]) -> StoreResult<ObjectId>;
    /// The ID of `bytes` when the store keeps them, without keeping them.
    fn find(&self, bytes: &[u8]) -> StoreResult<Option<ObjectId>>;
    fn get(&self, id: &ObjectId) -> StoreResult<Option<Vec<u8>>>;
    fn size(&self, id: &ObjectId) -> StoreResult<Option<u64>>;
    /// Removes the objects; IDs the store does not keep are passed over.
    fn remove(&self, ids: &[ObjectId]) -> StoreResult<()>;
}

/// Objects in a table of the database. The ID is the table's serial number; a unique BLAKE3
/// digest keeps one row for the same bytes.
pub struct DatabaseObjects {
    db: Arc<Database>,
}

fn migrations() -> Vec<Migration> {
    vec![Migration {
        version: 1,
        changes: vec![Change::CreateTable(
            TableDef::new("objects")
                .column("id", ColumnType::Serial)
                .column("digest", ColumnType::Bytes)
                .column("data", ColumnType::Bytes)
                .column("size", ColumnType::Int)
                .column("created_at", ColumnType::Int)
                .unique(&["digest"]),
        )],
    }]
}

impl DatabaseObjects {
    pub fn open(db: Arc<Database>) -> StoreResult<Self> {
        db.migrate("objects", &migrations())?;
        Ok(DatabaseObjects { db })
    }

    fn by_digest(&self, digest: &[u8]) -> StoreResult<Option<ObjectId>> {
        Ok(self
            .db
            .row("SELECT id FROM objects WHERE digest = $1", &[digest.into()])?
            .map(|row| row.int(0))
            .transpose()?
            .map(|id| ObjectId(id.to_string())))
    }
}

/// The serial number in an ID of this store, or `None` for an ID it never gave.
fn serial(id: &ObjectId) -> Option<i64> {
    id.0.parse().ok()
}

impl ObjectStore for DatabaseObjects {
    fn put(&self, bytes: &[u8]) -> StoreResult<ObjectId> {
        let digest = blake3::hash(bytes);
        if let Some(id) = self.by_digest(digest.as_bytes())? {
            return Ok(id);
        }
        let inserted = self.db.row(
            "INSERT INTO objects (digest, data, size, created_at) VALUES ($1, $2, $3, $4) \
             ON CONFLICT DO NOTHING RETURNING id",
            &[
                digest.as_bytes().as_slice().into(),
                bytes.into(),
                DbValue::from(bytes.len() as u64),
                DbValue::Int(Millis::now().0),
            ],
        )?;
        match inserted {
            Some(row) => Ok(ObjectId(row.int(0)?.to_string())),
            // Another writer kept the same bytes between the two statements.
            None => self.by_digest(digest.as_bytes())?.ok_or_else(|| {
                super::StoreError::corrupt("an object vanished while it was being kept")
            }),
        }
    }

    fn find(&self, bytes: &[u8]) -> StoreResult<Option<ObjectId>> {
        self.by_digest(blake3::hash(bytes).as_bytes())
    }

    fn get(&self, id: &ObjectId) -> StoreResult<Option<Vec<u8>>> {
        let Some(serial) = serial(id) else {
            return Ok(None);
        };
        Ok(self
            .db
            .row(
                "SELECT data FROM objects WHERE id = $1",
                &[DbValue::Int(serial)],
            )?
            .map(|row| row.opt_bytes(0))
            .transpose()?
            .flatten())
    }

    fn size(&self, id: &ObjectId) -> StoreResult<Option<u64>> {
        let Some(serial) = serial(id) else {
            return Ok(None);
        };
        Ok(self
            .db
            .row(
                "SELECT size FROM objects WHERE id = $1",
                &[DbValue::Int(serial)],
            )?
            .map(|row| row.int(0))
            .transpose()?
            .map(|size| size as u64))
    }

    fn remove(&self, ids: &[ObjectId]) -> StoreResult<()> {
        for serial in ids.iter().filter_map(serial) {
            self.db
                .execute("DELETE FROM objects WHERE id = $1", &[DbValue::Int(serial)])?;
        }
        Ok(())
    }
}
