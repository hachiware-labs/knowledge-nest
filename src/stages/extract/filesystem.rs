//! `source.filesystem`: the files of a local folder, with walkdir.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::Value;

use super::{FileEntry, Source};
use crate::framework::module::StepError;

pub const NAME: &str = "source.filesystem";
/// The source the entries of `source.filesystem` belong to.
pub const SOURCE: &str = "docs";

pub struct Filesystem {
    /// The project root, which `path` is relative to.
    pub project: PathBuf,
}

impl Filesystem {
    /// The folder `args` points at.
    pub fn folder(&self, args: &Value) -> PathBuf {
        let path = args.get("path").and_then(Value::as_str).unwrap_or("./docs");
        self.project.join(path)
    }
}

fn exclude(args: &Value) -> Vec<String> {
    args.get("exclude")
        .and_then(Value::as_array)
        .map(|patterns| {
            patterns
                .iter()
                .filter_map(|pattern| pattern.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn failure(message: String) -> StepError {
    StepError::new("SOURCE_UNREADABLE", message)
}

impl Source for Filesystem {
    fn name(&self) -> &str {
        NAME
    }

    fn version(&self) -> &str {
        "1+walkdir-2"
    }

    /// Files under the folder, skipping names that start with a dot, `node_modules`, links and
    /// the patterns of `exclude`, ordered by path.
    fn scan(&self, args: &Value) -> Result<Vec<FileEntry>, StepError> {
        let root = dunce::canonicalize(self.folder(args)).map_err(|error| {
            failure(format!(
                "Could not open {}: {error}",
                self.folder(args).display()
            ))
        })?;
        if !root.is_dir() {
            return Err(failure(format!("{} is not a folder", root.display())));
        }
        let exclude = exclude(args);
        let walker = walkdir::WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|entry| {
                let name = entry.file_name().to_string_lossy();
                entry.depth() == 0 || !(name.starts_with('.') || name == "node_modules")
            });
        let mut entries = Vec::new();
        for entry in walker {
            let entry = entry.map_err(|error| failure(error.to_string()))?;
            if !entry.file_type().is_file() {
                continue;
            }
            let path = relative(&root, entry.path())?;
            if exclude
                .iter()
                .any(|pattern| crate::glob::matches(&path, pattern))
            {
                continue;
            }
            let metadata = entry
                .metadata()
                .map_err(|error| failure(format!("Could not read {path}: {error}")))?;
            let modified = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |duration| duration.as_millis() as i64);
            entries.push(FileEntry {
                source: SOURCE.to_owned(),
                path,
                size: metadata.len(),
                modified,
            });
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(entries)
    }
}

fn relative(root: &Path, path: &Path) -> Result<String, StepError> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| failure(format!("{} is outside {}", path.display(), root.display())))?;
    Ok(relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/"))
}
