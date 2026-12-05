//! Modules of steps (docs/framework.md, 9.1). A module takes input snapshots and returns the items
//! and type of its output; the engine makes the list and the snapshot, so the order of writes is
//! kept in one place. `StepContext` is what a module reaches the stores and the run log through.

use std::fmt;
use std::sync::Mutex;

use serde_json::Value;

use super::objects::ObjectStore;
use super::runlog::{Entry, Observation, ProcessId, Progress, RunLog};
use super::snapshots::{Snapshot, SnapshotStore, read_list};
use super::types::Type;
use super::{Millis, ObjectId, StepId, StoreError, StoreResult};

/// The code of a step error when an input's type does not fit.
pub const TYPE_MISMATCH: &str = "TYPE_MISMATCH";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepError {
    pub code: String,
    pub message: String,
}

impl StepError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        StepError {
            code: code.to_owned(),
            message: message.into(),
        }
    }

    /// The input `what` was `found` where the module takes `expected`.
    pub fn mismatch(what: &str, expected: &str, found: &Type) -> Self {
        StepError::new(
            TYPE_MISMATCH,
            format!("{what}: expected {expected}, found {found}"),
        )
    }
}

impl fmt::Display for StepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for StepError {}

impl From<StoreError> for StepError {
    fn from(error: StoreError) -> Self {
        StepError::new("STORE", error.to_string())
    }
}

/// What a step made: the type of its snapshot and the items of its list.
#[derive(Debug, Clone, PartialEq)]
pub struct StepOutput {
    /// Concrete: the planned type with its open arguments filled.
    pub ty: Type,
    pub items: Vec<String>,
    pub degraded: bool,
    pub counts: Value,
    pub stats: Value,
}

impl StepOutput {
    pub fn new(ty: Type, items: Vec<String>) -> Self {
        StepOutput {
            ty,
            items,
            degraded: false,
            counts: Value::Null,
            stats: Value::Null,
        }
    }
}

pub trait StepModule: Send + Sync {
    fn name(&self) -> &str;
    /// Part of the processing's identity: change it when the module makes something else.
    fn version(&self) -> &str;
    /// Whether the module reads the world outside (a folder). Its steps have no key and are never
    /// taken whole from an earlier step.
    fn external(&self) -> bool {
        false
    }
    /// The type of the output for inputs of these types, or `TYPE_MISMATCH`. Input types may have
    /// open arguments while a plan is checked, and the result may too.
    fn output_type(&self, inputs: &[&Type], args: &Value) -> Result<Type, StepError>;
    fn run(
        &self,
        inputs: &[Snapshot],
        args: &Value,
        cx: &mut StepContext<'_>,
    ) -> Result<StepOutput, StepError>;
}

/// Entries are written in batches of this many.
const BATCH: usize = 512;

pub struct StepContext<'a> {
    objects: &'a dyn ObjectStore,
    snapshots: &'a dyn SnapshotStore,
    runs: &'a dyn RunLog,
    step: StepId,
    process: ProcessId,
    source: Option<String>,
    pending: Vec<Entry>,
    progress: &'a Mutex<Option<Progress>>,
}

impl<'a> StepContext<'a> {
    pub(crate) fn new(
        objects: &'a dyn ObjectStore,
        snapshots: &'a dyn SnapshotStore,
        runs: &'a dyn RunLog,
        step: StepId,
        process: ProcessId,
        source: Option<String>,
        progress: &'a Mutex<Option<Progress>>,
    ) -> Self {
        StepContext {
            objects,
            snapshots,
            runs,
            step,
            process,
            source,
            pending: Vec::new(),
            progress,
        }
    }

    pub fn objects(&self) -> &dyn ObjectStore {
        self.objects
    }

    pub fn snapshots(&self) -> &dyn SnapshotStore {
        self.snapshots
    }

    pub fn step(&self) -> StepId {
        self.step
    }

    pub fn source(&self) -> Option<&str> {
        self.source.as_deref()
    }

    /// The items of a snapshot's list.
    pub fn items(&self, snapshot: &Snapshot) -> StoreResult<Vec<String>> {
        read_list(self.objects, &snapshot.list)
    }

    /// What the same processing made from `input` before, in order, when all those objects are
    /// still kept. `None` when nothing was made from it, or something made is gone.
    pub fn reuse(&mut self, input: &ObjectId) -> StoreResult<Option<Vec<ObjectId>>> {
        let pending: Vec<ObjectId> = self
            .pending
            .iter()
            .filter_map(|entry| match entry {
                Entry::Produced {
                    input: done,
                    output,
                    ..
                } if done == input => Some(output.clone()),
                _ => None,
            })
            .collect();
        if !pending.is_empty() {
            return Ok(Some(pending));
        }
        let outputs = self.runs.produced(&self.process, input)?;
        if outputs.is_empty() {
            return Ok(None);
        }
        for output in &outputs {
            if self.objects.size(output)?.is_none() {
                return Ok(None);
            }
        }
        Ok(Some(outputs))
    }

    /// Records that this step made `output` from `input`. Call it once for each output, in
    /// order, when one input makes several.
    pub fn produced(&mut self, input: ObjectId, output: ObjectId) -> StoreResult<()> {
        self.push(Entry::Produced {
            step: self.step,
            input,
            output,
        })
    }

    /// Records a name read from outside, as `source` of this step.
    pub fn observed(
        &mut self,
        name: &str,
        size: u64,
        modified: Millis,
        object: Option<ObjectId>,
    ) -> StoreResult<()> {
        self.push(Entry::Observed {
            step: self.step,
            name: name.to_owned(),
            size,
            modified,
            object,
        })
    }

    /// The last observation of `name` in this step's source.
    pub fn last_observed(&self, name: &str) -> StoreResult<Option<Observation>> {
        let source = self.source.as_deref().unwrap_or_default();
        if let Some(Entry::Observed {
            step,
            name,
            size,
            modified,
            object,
        }) = self
            .pending
            .iter()
            .rev()
            .find(|entry| matches!(entry, Entry::Observed { name: seen, .. } if seen == name))
        {
            return Ok(Some(Observation {
                step: *step,
                name: name.clone(),
                size: *size,
                modified: *modified,
                object: object.clone(),
                recorded_at: Millis::now(),
            }));
        }
        self.runs.last_observed(source, name)
    }

    /// Records an item that failed; the step goes on.
    pub fn failed(&mut self, name: &str, code: &str, message: &str) -> StoreResult<()> {
        self.push(Entry::Failed {
            step: self.step,
            name: name.to_owned(),
            code: code.to_owned(),
            message: message.to_owned(),
        })
    }

    /// How many items of how many this step has done; sent with the next heartbeat.
    pub fn progress(&self, done: u64, total: Option<u64>) {
        let mut progress = self
            .progress
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *progress = Some(Progress {
            step: self.step,
            done,
            total,
        });
    }

    fn push(&mut self, entry: Entry) -> StoreResult<()> {
        self.pending.push(entry);
        if self.pending.len() >= BATCH {
            self.flush()?;
        }
        Ok(())
    }

    /// Writes the entries not yet written.
    pub fn flush(&mut self) -> StoreResult<()> {
        if !self.pending.is_empty() {
            self.runs.record(&self.pending)?;
            self.pending.clear();
        }
        Ok(())
    }
}
