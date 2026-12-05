//! The storage of a project (docs/framework.md, 11): which database, and where objects go, as
//! `storage` in `KnowledgeNestfile.yaml` says. The URL of PostgreSQL comes from an environment
//! variable, as it holds a password.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use super::db::{Database, PostgresDriver, SqliteDriver};
use super::objects::{DatabaseObjects, ObjectStore};
use super::runlog::{DatabaseRunLog, RunLog};
use super::snapshots::{DatabaseSnapshots, SnapshotStore};
use super::{StoreError, StoreErrorKind, StoreResult};

pub const DEFAULT_URL_ENV: &str = "KNOWLEDGE_NEST_DATABASE_URL";
/// The SQLite file, from the project folder.
pub const DEFAULT_SQLITE_PATH: &str = ".knowledge-nest/nest.sqlite";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseConfig {
    Sqlite {
        path: Option<PathBuf>,
    },
    Postgres {
        url_env: String,
        schema: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectsConfig {
    /// In a table of the database.
    Database,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageConfig {
    pub database: DatabaseConfig,
    pub objects: ObjectsConfig,
}

impl Default for StorageConfig {
    fn default() -> Self {
        StorageConfig {
            database: DatabaseConfig::Sqlite { path: None },
            objects: ObjectsConfig::Database,
        }
    }
}

fn invalid(message: impl Into<String>) -> StoreError {
    StoreError::invalid(message)
}

fn text<'a>(section: &'a Value, key: &str, at: &str) -> StoreResult<Option<&'a str>> {
    match section.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(invalid(format!("{at}.{key} must be a string"))),
    }
}

fn only(section: &Value, keys: &[&str], at: &str) -> StoreResult<()> {
    match section {
        Value::Null => Ok(()),
        Value::Object(entries) => match entries.keys().find(|key| !keys.contains(&key.as_str())) {
            Some(key) => Err(invalid(format!("{at} has no setting {key}"))),
            None => Ok(()),
        },
        _ => Err(invalid(format!("{at} must be a mapping"))),
    }
}

impl StorageConfig {
    /// Reads the `storage` section; missing parts take their defaults.
    pub fn from_json(storage: &Value) -> StoreResult<Self> {
        only(storage, &["database", "objects"], "storage")?;
        let database = storage.get("database").unwrap_or(&Value::Null);
        only(
            database,
            &["use", "path", "url_env", "schema"],
            "storage.database",
        )?;
        let database = match text(database, "use", "storage.database")?.unwrap_or("sqlite") {
            "sqlite" => {
                for key in ["url_env", "schema"] {
                    if database.get(key).is_some() {
                        return Err(invalid(format!("storage.database.{key} is for postgres")));
                    }
                }
                DatabaseConfig::Sqlite {
                    path: text(database, "path", "storage.database")?.map(PathBuf::from),
                }
            }
            "postgres" => {
                if database.get("path").is_some() {
                    return Err(invalid("storage.database.path is for sqlite"));
                }
                DatabaseConfig::Postgres {
                    url_env: text(database, "url_env", "storage.database")?
                        .unwrap_or(DEFAULT_URL_ENV)
                        .to_owned(),
                    schema: text(database, "schema", "storage.database")?.map(str::to_owned),
                }
            }
            other => {
                return Err(invalid(format!(
                    "storage.database.use is sqlite or postgres, not {other}"
                )));
            }
        };
        let objects = storage.get("objects").unwrap_or(&Value::Null);
        only(objects, &["use"], "storage.objects")?;
        let objects = match text(objects, "use", "storage.objects")?.unwrap_or("database") {
            "database" => ObjectsConfig::Database,
            other => {
                return Err(invalid(format!(
                    "storage.objects.use is database, not {other}"
                )));
            }
        };
        Ok(StorageConfig { database, objects })
    }
}

/// The opened parts of a project's storage.
#[derive(Clone)]
pub struct Storage {
    pub db: Arc<Database>,
    pub objects: Arc<dyn ObjectStore>,
    pub snapshots: Arc<dyn SnapshotStore>,
    pub runs: Arc<dyn RunLog>,
}

impl Storage {
    /// Opens the storage of the project in `project`, creating and migrating its tables.
    pub fn open(config: &StorageConfig, project: &Path) -> StoreResult<Self> {
        let db = match &config.database {
            DatabaseConfig::Sqlite { path } => {
                let path = project.join(path.as_deref().unwrap_or(Path::new(DEFAULT_SQLITE_PATH)));
                Database::new(Box::new(SqliteDriver::open(&path)?))
            }
            DatabaseConfig::Postgres { url_env, schema } => {
                let url = std::env::var(url_env).map_err(|_| {
                    StoreError::new(
                        StoreErrorKind::Unavailable,
                        format!("set the environment variable {url_env} to the PostgreSQL URL"),
                    )
                })?;
                Database::new(Box::new(PostgresDriver::open(&url, schema.as_deref())?))
            }
        };
        Storage::on(Arc::new(db), config.objects)
    }

    /// The stores on an open database.
    pub fn on(db: Arc<Database>, objects: ObjectsConfig) -> StoreResult<Self> {
        let objects: Arc<dyn ObjectStore> = match objects {
            ObjectsConfig::Database => Arc::new(DatabaseObjects::open(db.clone())?),
        };
        Ok(Storage {
            objects,
            snapshots: Arc::new(DatabaseSnapshots::open(db.clone())?),
            runs: Arc::new(DatabaseRunLog::open(db.clone())?),
            db,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_the_storage_section() {
        assert_eq!(
            StorageConfig::from_json(&Value::Null).unwrap(),
            StorageConfig::default()
        );
        assert_eq!(
            StorageConfig::from_json(
                &json!({ "database": { "use": "postgres", "schema": "my_docs" } })
            )
            .unwrap(),
            StorageConfig {
                database: DatabaseConfig::Postgres {
                    url_env: DEFAULT_URL_ENV.into(),
                    schema: Some("my_docs".into())
                },
                objects: ObjectsConfig::Database,
            }
        );
        assert_eq!(
            StorageConfig::from_json(&json!({ "database": { "path": "data/x.sqlite" } }))
                .unwrap()
                .database,
            DatabaseConfig::Sqlite {
                path: Some("data/x.sqlite".into())
            }
        );
        for wrong in [
            json!({ "database": { "use": "mysql" } }),
            json!({ "database": { "url": "postgres://" } }),
            json!({ "database": { "use": "sqlite", "schema": "x" } }),
            json!({ "objects": { "use": "s3" } }),
            json!({ "other": 1 }),
        ] {
            assert!(StorageConfig::from_json(&wrong).is_err(), "{wrong}");
        }
    }
}
