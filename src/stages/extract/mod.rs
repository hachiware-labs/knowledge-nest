//! The extract stage (docs/extract.md).
//!
//! ```text
//!  Source (module)   -> Files: FileEntry items
//!  select (layer)    -> Files: the entries one loader takes, one step per loader
//!  Loader (module)   -> Documents: 0 or more items per entry, one step per loader
//!  collect (layer)   -> Documents: the loaders' items together
//! ```
//!
//! A file no loader could read is recorded as `Failed` in the run log and never reaches the
//! snapshot later stages read.

pub mod filesystem;
pub mod loaders;
pub mod plan;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::framework::ObjectId;
use crate::framework::module::{StepContext, StepError, StepModule, StepOutput, TYPE_MISMATCH};
use crate::framework::snapshots::Snapshot;
use crate::framework::types::{ItemShape, Type, TypeDef, TypeRegistry};

pub const FILES: &str = "Files";
pub const DOCUMENTS: &str = "Documents";

/// A file a source found. Its object changes when any field changes, so a moved or touched file
/// is read again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub source: String,
    /// The place in the source, with `/` separators.
    pub path: String,
    pub size: u64,
    /// Milliseconds since 1970-01-01 UTC.
    pub modified: i64,
}

impl FileEntry {
    /// The name the run log records the file by.
    pub fn name(&self) -> String {
        format!("{}:{}", self.source, self.path)
    }
}

/// What a loader read from a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub source: String,
    pub path: String,
    pub content: Content,
}

/// The content of a document. Provisional: its shape is settled with the transform stage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Content {
    /// `markdown` or `text`.
    pub format: String,
    pub text: String,
    /// Where parts of the text are in the original (pages, lines, boxes), when the loader knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locations: Option<Value>,
}

pub fn files_type() -> Type {
    Type::new(FILES, 1, Vec::new())
}

pub fn documents_type() -> Type {
    Type::new(DOCUMENTS, 1, Vec::new())
}

pub fn register_types(types: &mut TypeRegistry) {
    types.register(TypeDef {
        name: FILES.into(),
        version: 1,
        reads: Vec::new(),
        params: Vec::new(),
        items: ItemShape::Objects,
        description: "Files a source found: FileEntry items.".into(),
    });
    types.register(TypeDef {
        name: DOCUMENTS.into(),
        version: 1,
        reads: Vec::new(),
        params: Vec::new(),
        items: ItemShape::Objects,
        description: "What loaders read: Document items.".into(),
    });
}

/// Lists the files of a place. Reads sizes and times only, never the files.
pub trait Source: Send + Sync {
    fn name(&self) -> &str;
    fn version(&self) -> &str;
    fn scan(&self, args: &Value) -> Result<Vec<FileEntry>, StepError>;
}

/// Reads one file into 0 or more documents.
pub trait Loader: Send + Sync {
    fn name(&self) -> &str;
    /// Includes the version of the library that reads.
    fn version(&self) -> &str;
    /// The extensions of the loader's default rule, lower case with the dot.
    fn default_extensions(&self) -> &[&'static str];
    /// Whether `loader.auto` takes the loader's default rule. Loaders that need something
    /// prepared first are taken only when they are written.
    fn in_auto(&self) -> bool {
        true
    }
    /// The arguments as the step records them, which decide what the loader makes. A loader may
    /// add what it finds out before running, such as the version of an external command.
    fn prepare(&self, args: &Value) -> Result<Value, String> {
        match args {
            Value::Object(entries) if entries.is_empty() => Ok(Value::Null),
            Value::Null => Ok(Value::Null),
            _ => Err(format!("{} takes no arguments but match", self.name())),
        }
    }
    /// Reads `file`, which is at `local`.
    fn load(&self, file: &FileEntry, local: &Path, args: &Value) -> Result<Vec<Document>, String>;
}

/// Where the files of each source are on this machine. Kept out of the entries, so moving the
/// project does not read everything again.
#[derive(Debug, Clone, Default)]
pub struct Places {
    roots: BTreeMap<String, PathBuf>,
}

impl Places {
    pub fn insert(&mut self, source: &str, root: PathBuf) {
        self.roots.insert(source.to_owned(), root);
    }

    pub fn resolve(&self, file: &FileEntry) -> Option<PathBuf> {
        let root = self.roots.get(&file.source)?;
        Some(file.path.split('/').fold(root.clone(), |path, part| path.join(part)))
    }
}

fn read_entry(cx: &StepContext<'_>, id: &str) -> Result<FileEntry, StepError> {
    let bytes = cx
        .objects()
        .get(&ObjectId(id.to_owned()))?
        .ok_or_else(|| StepError::new("STORE", format!("the file entry {id} is missing")))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| StepError::new("STORE", format!("the file entry {id}: {error}")))
}

fn only_files(name: &str, inputs: &[&Type]) -> Result<(), StepError> {
    match inputs {
        [input] if input.name == FILES => Ok(()),
        [input] => Err(StepError::mismatch(name, FILES, input)),
        _ => Err(StepError::new(
            TYPE_MISMATCH,
            format!("{name} takes one {FILES} input"),
        )),
    }
}

/// The step of a source.
pub struct SourceStep(pub Arc<dyn Source>);

impl StepModule for SourceStep {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn version(&self) -> &str {
        self.0.version()
    }

    fn external(&self) -> bool {
        true
    }

    fn output_type(&self, inputs: &[&Type], _args: &Value) -> Result<Type, StepError> {
        if !inputs.is_empty() {
            return Err(StepError::new(
                TYPE_MISMATCH,
                format!("{} takes no input", self.0.name()),
            ));
        }
        Ok(files_type())
    }

    fn run(
        &self,
        _inputs: &[Snapshot],
        args: &Value,
        cx: &mut StepContext<'_>,
    ) -> Result<StepOutput, StepError> {
        let entries = self.0.scan(args)?;
        let mut items = Vec::with_capacity(entries.len());
        for (done, entry) in entries.iter().enumerate() {
            let bytes = serde_json::to_vec(entry)
                .map_err(|error| StepError::new("STORE", error.to_string()))?;
            items.push(cx.objects().put(&bytes)?.0);
            cx.progress(done as u64 + 1, Some(entries.len() as u64));
        }
        let mut output = StepOutput::new(files_type(), items);
        output.counts = json!({ "files": entries.len() });
        Ok(output)
    }
}

/// One rule of `select`: files it matches go to `loader`, the label of a loader's step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub loader: String,
    /// Written patterns, matched against the path in the source.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub r#match: Vec<String>,
    /// A default rule: extensions, lower case with the dot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<String>,
}

impl Rule {
    fn matches(&self, path: &str) -> bool {
        if self
            .r#match
            .iter()
            .any(|pattern| crate::glob::matches(path, pattern))
        {
            return true;
        }
        let name = path.rsplit('/').next().unwrap_or(path);
        let extension = match name.rfind('.') {
            Some(0) | None => return false,
            Some(index) => name[index..].to_lowercase(),
        };
        self.extensions.contains(&extension)
    }
}

/// The arguments of a `select` step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectArgs {
    /// The label of the loader this step selects for.
    pub loader: String,
    /// All rules, in the order they are matched.
    pub rules: Vec<Rule>,
    /// What to do with files no rule matches: `error`, `skip` (recorded as `Failed`), or nothing.
    /// Set on one step of the stage only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unrouted: Option<String>,
}

pub const SELECT: &str = "extract.select";
pub const COLLECT: &str = "extract.collect";

/// The common part that routes files to loaders, by the first rule that matches.
pub struct SelectStep;

impl StepModule for SelectStep {
    fn name(&self) -> &str {
        SELECT
    }

    fn version(&self) -> &str {
        "1"
    }

    fn output_type(&self, inputs: &[&Type], _args: &Value) -> Result<Type, StepError> {
        only_files(SELECT, inputs)?;
        Ok(files_type())
    }

    fn run(
        &self,
        inputs: &[Snapshot],
        args: &Value,
        cx: &mut StepContext<'_>,
    ) -> Result<StepOutput, StepError> {
        let args: SelectArgs = serde_json::from_value(args.clone())
            .map_err(|error| StepError::new("ARGS_INVALID", error.to_string()))?;
        let items = cx.items(&inputs[0])?;
        let mut selected = Vec::new();
        let mut unrouted = Vec::new();
        for id in &items {
            let entry = read_entry(cx, id)?;
            match args.rules.iter().find(|rule| rule.matches(&entry.path)) {
                Some(rule) if rule.loader == args.loader => selected.push(id.clone()),
                Some(_) => {}
                None => unrouted.push(entry.name()),
            }
        }
        match args.unrouted.as_deref() {
            Some("error") if !unrouted.is_empty() => {
                let shown: Vec<&str> = unrouted.iter().take(5).map(String::as_str).collect();
                let more = unrouted.len().saturating_sub(shown.len());
                return Err(StepError::new(
                    "UNSUPPORTED",
                    format!(
                        "No loader reads {} file(s): {}{}",
                        unrouted.len(),
                        shown.join(", "),
                        if more > 0 {
                            format!(" and {more} more")
                        } else {
                            String::new()
                        }
                    ),
                ));
            }
            // `text` reads these files as text in `nest build` only, so far (docs/extract.md 11):
            // here they are recorded as skipped, not dropped unseen.
            Some("skip" | "text") => {
                for name in &unrouted {
                    cx.failed(name, "UNSUPPORTED", "No loader reads this file")?;
                }
            }
            _ => {}
        }
        let mut output = StepOutput::new(files_type(), selected);
        output.counts = json!({ "files": output.items.len(), "unrouted": unrouted.len() });
        Ok(output)
    }
}

/// The step of a loader.
pub struct LoaderStep {
    pub loader: Arc<dyn Loader>,
    pub places: Arc<Places>,
}

impl StepModule for LoaderStep {
    fn name(&self) -> &str {
        self.loader.name()
    }

    fn version(&self) -> &str {
        self.loader.version()
    }

    fn output_type(&self, inputs: &[&Type], _args: &Value) -> Result<Type, StepError> {
        only_files(self.loader.name(), inputs)?;
        Ok(documents_type())
    }

    fn run(
        &self,
        inputs: &[Snapshot],
        args: &Value,
        cx: &mut StepContext<'_>,
    ) -> Result<StepOutput, StepError> {
        let items = cx.items(&inputs[0])?;
        let mut out = Vec::new();
        let (mut read, mut reused, mut failed) = (0u64, 0u64, 0u64);
        for (done, id) in items.iter().enumerate() {
            let input = ObjectId(id.clone());
            if let Some(outputs) = cx.reuse(&input)? {
                out.extend(outputs.into_iter().map(|output| output.0));
                reused += 1;
            } else {
                let entry = read_entry(cx, id)?;
                let loaded = match self.places.resolve(&entry) {
                    Some(local) => self.loader.load(&entry, &local, args),
                    None => Err(format!("No place is known for source {}", entry.source)),
                };
                match loaded {
                    Ok(documents) => {
                        for document in &documents {
                            let bytes = serde_json::to_vec(document)
                                .map_err(|error| StepError::new("STORE", error.to_string()))?;
                            let output = cx.objects().put(&bytes)?;
                            cx.produced(input.clone(), output.clone())?;
                            out.push(output.0);
                        }
                        read += 1;
                    }
                    Err(message) => {
                        cx.failed(&entry.name(), "LOAD_FAILED", &message)?;
                        failed += 1;
                    }
                }
            }
            cx.progress(done as u64 + 1, Some(items.len() as u64));
        }
        let mut output = StepOutput::new(documents_type(), out);
        output.degraded = failed > 0;
        output.counts = json!({
            "files": items.len(),
            "read": read,
            "reused": reused,
            "failed": failed,
            "documents": output.items.len(),
        });
        Ok(output)
    }
}

/// The common part that puts the documents of all loaders into one snapshot.
pub struct CollectStep;

impl StepModule for CollectStep {
    fn name(&self) -> &str {
        COLLECT
    }

    fn version(&self) -> &str {
        "1"
    }

    fn output_type(&self, inputs: &[&Type], _args: &Value) -> Result<Type, StepError> {
        if let Some(input) = inputs.iter().find(|input| input.name != DOCUMENTS) {
            return Err(StepError::mismatch(COLLECT, DOCUMENTS, input));
        }
        Ok(documents_type())
    }

    fn run(
        &self,
        inputs: &[Snapshot],
        _args: &Value,
        cx: &mut StepContext<'_>,
    ) -> Result<StepOutput, StepError> {
        let mut items = Vec::new();
        for input in inputs {
            items.extend(cx.items(input)?);
        }
        let mut output = StepOutput::new(documents_type(), items);
        output.counts = json!({ "documents": output.items.len() });
        Ok(output)
    }
}
