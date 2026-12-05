//! The run log (docs/framework.md, 8): runs, their steps, entries recorded by steps, and names.
//! A step made one output snapshot from input snapshots with a module and its arguments, so the
//! lineage of every snapshot is in the steps alone.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};

use super::db::{
    Change, ColumnType, Database, DbErrorKind, DbValue, Migration, OnConflict, Row, TableDef,
};
use super::types::Type;
use super::{Millis, ObjectId, RunId, SnapshotId, StepId, StoreError, StoreErrorKind, StoreResult};

/// Who started a run, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    pub host: String,
    pub user: String,
}

impl Actor {
    /// The machine and the user of this process, from the environment.
    pub fn current() -> Self {
        let read = |names: &[&str]| {
            names
                .iter()
                .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
                .unwrap_or_else(|| "unknown".to_owned())
        };
        Actor {
            host: read(&["COMPUTERNAME", "HOSTNAME"]),
            user: read(&["USERNAME", "USER"]),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunEnd {
    Succeeded,
    Failed,
    Cancelled,
}

impl RunEnd {
    fn as_str(self) -> &'static str {
        match self {
            RunEnd::Succeeded => "succeeded",
            RunEnd::Failed => "failed",
            RunEnd::Cancelled => "cancelled",
        }
    }

    fn parse(text: &str) -> StoreResult<Self> {
        match text {
            "succeeded" => Ok(RunEnd::Succeeded),
            "failed" => Ok(RunEnd::Failed),
            "cancelled" => Ok(RunEnd::Cancelled),
            other => Err(StoreError::corrupt(format!("a run ended as {other:?}"))),
        }
    }
}

/// How far a run has got: in which step, how many items of how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub step: StepId,
    pub done: u64,
    pub total: Option<u64>,
}

impl Progress {
    fn to_json(self) -> Value {
        json!({ "step": self.step.0, "done": self.done, "total": self.total })
    }

    fn from_json(value: &Value) -> Option<Self> {
        Some(Progress {
            step: StepId(value.get("step")?.as_i64()?),
            done: value.get("done")?.as_u64()?,
            total: value.get("total").and_then(Value::as_u64),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRun {
    pub command: String,
    pub config: Option<ObjectId>,
    pub plan: Option<ObjectId>,
    pub cause: Option<RunId>,
    pub actor: Actor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub id: RunId,
    pub command: String,
    pub config: Option<ObjectId>,
    pub plan: Option<ObjectId>,
    pub cause: Option<RunId>,
    pub actor: Actor,
    pub started_at: Millis,
    pub heartbeat_at: Millis,
    pub progress: Option<Progress>,
    pub ended: Option<(RunEnd, Millis)>,
}

/// A module as a step used it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleUse {
    pub name: String,
    pub version: String,
    pub args: Value,
}

/// The same processing: a module's name, version and arguments. Steps that differ share it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcessId(pub String);

impl ProcessId {
    pub fn of(module: &ModuleUse) -> Self {
        let text = crate::records::canonical(&json!({
            "module": module.name,
            "version": module.version,
            "args": module.args,
        }));
        ProcessId(super::digest_hex(text.as_bytes()))
    }
}

/// A step's key: the processing and the input snapshots. Steps of the same key make the same
/// output, so a later one can take an earlier one's output.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StepKey(pub String);

impl StepKey {
    pub fn of(process: &ProcessId, inputs: &[SnapshotId]) -> Self {
        let mut text = process.0.clone();
        for input in inputs {
            text.push('\n');
            text.push_str(&input.0.to_string());
        }
        StepKey(super::digest_hex(text.as_bytes()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewStep {
    pub run: RunId,
    pub position: u32,
    pub stage: String,
    pub module: ModuleUse,
    pub process: ProcessId,
    pub inputs: Vec<SnapshotId>,
    /// The planned type; it may have arguments still to be decided.
    pub output_type: Type,
    pub source: Option<String>,
    pub key: Option<StepKey>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Ran and made a new snapshot.
    Created,
    /// Ran, and the snapshot it made was there before.
    Unchanged,
    /// Did not run: took the output of an earlier step of the same key.
    Reused,
    Failed,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Created => "created",
            Outcome::Unchanged => "unchanged",
            Outcome::Reused => "reused",
            Outcome::Failed => "failed",
        }
    }

    fn parse(text: &str) -> StoreResult<Self> {
        match text {
            "created" => Ok(Outcome::Created),
            "unchanged" => Ok(Outcome::Unchanged),
            "reused" => Ok(Outcome::Reused),
            "failed" => Ok(Outcome::Failed),
            other => Err(StoreError::corrupt(format!("a step ended as {other:?}"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepEnd {
    pub outcome: Outcome,
    pub output: Option<SnapshotId>,
    pub degraded: bool,
    pub counts: Value,
    pub stats: Value,
    pub at: Millis,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub id: StepId,
    pub run: RunId,
    pub position: u32,
    pub stage: String,
    pub module: ModuleUse,
    pub process: ProcessId,
    pub inputs: Vec<SnapshotId>,
    pub output_type: Type,
    pub source: Option<String>,
    pub key: Option<StepKey>,
    pub started_at: Millis,
    pub ended: Option<StepEnd>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// This step's processing made `output` from the item `input`.
    Produced {
        step: StepId,
        input: ObjectId,
        output: ObjectId,
    },
    /// A name (a path) read from outside, its size and modification time, and the object it
    /// became when it was read.
    Observed {
        step: StepId,
        name: String,
        size: u64,
        modified: Millis,
        object: Option<ObjectId>,
    },
    /// An item that failed.
    Failed {
        step: StepId,
        name: String,
        code: String,
        message: String,
    },
    /// An object removed for good.
    Purged { run: RunId, object: ObjectId },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub step: StepId,
    pub name: String,
    pub size: u64,
    pub modified: Millis,
    pub object: Option<ObjectId>,
    pub recorded_at: Millis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub step: StepId,
    pub name: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum NameSpace {
    /// Tags, a space per type name.
    Tag {
        type_name: String,
    },
    Release,
}

impl NameSpace {
    fn key(&self) -> String {
        match self {
            NameSpace::Tag { type_name } => format!("tag:{type_name}"),
            NameSpace::Release => "release".to_owned(),
        }
    }

    fn parse(text: &str) -> StoreResult<Self> {
        match text.strip_prefix("tag:") {
            Some(type_name) => Ok(NameSpace::Tag {
                type_name: type_name.to_owned(),
            }),
            None if text == "release" => Ok(NameSpace::Release),
            None => Err(StoreError::corrupt(format!("no name space is {text:?}"))),
        }
    }
}

/// One move of a name. `snapshot` is `None` when the name was taken off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub space: NameSpace,
    pub name: String,
    pub seq: u64,
    pub snapshot: Option<SnapshotId>,
    pub run: RunId,
    pub at: Millis,
}

pub trait RunLog: Send + Sync {
    fn start_run(&self, run: NewRun) -> StoreResult<Run>;
    fn heartbeat(&self, run: RunId, progress: Option<Progress>) -> StoreResult<()>;
    fn end_run(&self, run: RunId, end: RunEnd) -> StoreResult<()>;
    fn run(&self, id: RunId) -> StoreResult<Option<Run>>;
    /// The newest runs first.
    fn runs(&self, limit: usize) -> StoreResult<Vec<Run>>;
    /// Runs not ended whose last heartbeat is newer than `stale_after` ago.
    fn live_runs(&self, stale_after: Millis) -> StoreResult<Vec<Run>>;

    fn start_step(&self, step: NewStep) -> StoreResult<Step>;
    fn end_step(&self, step: StepId, end: StepEnd) -> StoreResult<()>;
    fn step(&self, id: StepId) -> StoreResult<Option<Step>>;
    /// The steps of a run in the order of the plan.
    fn steps(&self, run: RunId) -> StoreResult<Vec<Step>>;
    /// The newest ended step of `key` that did not fail and has an output.
    fn reusable(&self, key: &StepKey) -> StoreResult<Option<Step>>;
    /// The step that made `snapshot`.
    fn producer(&self, snapshot: SnapshotId) -> StoreResult<Option<Step>>;
    /// The steps that took `snapshot` as an input.
    fn consumers(&self, snapshot: SnapshotId) -> StoreResult<Vec<Step>>;

    fn record(&self, entries: &[Entry]) -> StoreResult<()>;
    /// What the same processing made from `input` before: the outputs of the latest step that
    /// made any, in the order it recorded them. Empty when none did.
    fn produced(&self, process: &ProcessId, input: &ObjectId) -> StoreResult<Vec<ObjectId>>;
    fn last_observed(&self, source: &str, name: &str) -> StoreResult<Option<Observation>>;
    fn failures(&self, step: StepId) -> StoreResult<Vec<Failure>>;

    /// The last move of a name, including a move that took it off.
    fn name(&self, space: &NameSpace, name: &str) -> StoreResult<Option<Named>>;
    /// Moves a name if its last move is still `expected` (`None`: never moved). `Conflict` when
    /// another run moved it first.
    fn move_name(
        &self,
        space: &NameSpace,
        name: &str,
        expected: Option<u64>,
        to: Option<SnapshotId>,
        run: RunId,
    ) -> StoreResult<Named>;
    /// The names of a space that point at a snapshot now.
    fn names(&self, space: &NameSpace) -> StoreResult<Vec<Named>>;
    fn name_history(&self, space: &NameSpace, name: &str) -> StoreResult<Vec<Named>>;
}

pub struct DatabaseRunLog {
    db: Arc<Database>,
}

fn migrations() -> Vec<Migration> {
    use ColumnType::{Int, Json, Serial, Text};
    vec![Migration {
        version: 1,
        changes: vec![
            Change::CreateTable(
                TableDef::new("runs")
                    .column("id", Serial)
                    .column("command", Text)
                    .nullable("config", Text)
                    .nullable("plan", Text)
                    .nullable("cause", Int)
                    .column("host", Text)
                    .column("user_name", Text)
                    .column("started_at", Int)
                    .column("heartbeat_at", Int)
                    .nullable("progress", Json)
                    .nullable("ended_at", Int)
                    .nullable("outcome", Text),
            ),
            Change::CreateTable(
                TableDef::new("steps")
                    .column("id", Serial)
                    .column("run", Int)
                    .column("position", Int)
                    .column("stage", Text)
                    .column("module", Text)
                    .column("module_version", Text)
                    .column("args", Json)
                    .column("process", Text)
                    .column("output_type", Text)
                    .nullable("source", Text)
                    .nullable("step_key", Text)
                    .column("started_at", Int)
                    .nullable("ended_at", Int)
                    .nullable("outcome", Text)
                    .nullable("output", Int)
                    .nullable("degraded", Int)
                    .nullable("counts", Json)
                    .nullable("stats", Json),
            ),
            Change::index("steps", &["run"]),
            Change::index("steps", &["step_key"]),
            Change::index("steps", &["output"]),
            Change::CreateTable(
                TableDef::new("step_inputs")
                    .column("step", Int)
                    .column("position", Int)
                    .column("snapshot", Int)
                    .primary_key(&["step", "position"]),
            ),
            Change::index("step_inputs", &["snapshot"]),
            Change::CreateTable(
                // One input may make several outputs; `id` keeps the order they were made in.
                TableDef::new("produced")
                    .column("id", Serial)
                    .column("step", Int)
                    .column("process", Text)
                    .column("input", Text)
                    .column("output", Text)
                    .unique(&["step", "input", "output"]),
            ),
            Change::index("produced", &["process", "input"]),
            Change::CreateTable(
                TableDef::new("observed")
                    .column("step", Int)
                    .column("source", Text)
                    .column("name", Text)
                    .column("size", Int)
                    .column("modified", Int)
                    .nullable("object", Text)
                    .column("recorded_at", Int),
            ),
            Change::index("observed", &["source", "name"]),
            Change::CreateTable(
                TableDef::new("failures")
                    .column("step", Int)
                    .column("name", Text)
                    .column("code", Text)
                    .column("message", Text),
            ),
            Change::index("failures", &["step"]),
            Change::CreateTable(
                TableDef::new("purged")
                    .column("run", Int)
                    .column("object", Text)
                    .column("purged_at", Int),
            ),
            Change::index("purged", &["object"]),
            Change::CreateTable(
                TableDef::new("names")
                    .column("space", Text)
                    .column("name", Text)
                    .column("seq", Int)
                    .nullable("snapshot", Int)
                    .column("run", Int)
                    .column("moved_at", Int)
                    .primary_key(&["space", "name", "seq"]),
            ),
        ],
    }]
}

const RUN_COLUMNS: &str = "id, command, config, plan, cause, host, user_name, started_at, heartbeat_at, progress, ended_at, outcome";
const STEP_COLUMNS: &str = "id, run, position, stage, module, module_version, args, process, output_type, \
                            source, step_key, started_at, ended_at, outcome, output, degraded, counts, stats";
const NAME_COLUMNS: &str = "space, name, seq, snapshot, run, moved_at";

fn run_of(row: &Row) -> StoreResult<Run> {
    let ended = match (row.opt_int(10)?, row.opt_text(11)?) {
        (Some(at), Some(outcome)) => Some((RunEnd::parse(&outcome)?, Millis(at))),
        _ => None,
    };
    Ok(Run {
        id: RunId(row.int(0)?),
        command: row.text(1)?,
        config: row.opt_text(2)?.map(ObjectId),
        plan: row.opt_text(3)?.map(ObjectId),
        cause: row.opt_int(4)?.map(RunId),
        actor: Actor {
            host: row.text(5)?,
            user: row.text(6)?,
        },
        started_at: Millis(row.int(7)?),
        heartbeat_at: Millis(row.int(8)?),
        progress: Progress::from_json(&row.json(9)?),
        ended,
    })
}

fn step_of(row: &Row, inputs: Vec<SnapshotId>) -> StoreResult<Step> {
    let output_type =
        Type::parse(&row.text(8)?).map_err(|error| StoreError::corrupt(error.to_string()))?;
    let ended = match (row.opt_int(12)?, row.opt_text(13)?) {
        (Some(at), Some(outcome)) => Some(StepEnd {
            outcome: Outcome::parse(&outcome)?,
            output: row.opt_int(14)?.map(SnapshotId),
            degraded: row.opt_int(15)?.unwrap_or(0) != 0,
            counts: row.json(16)?,
            stats: row.json(17)?,
            at: Millis(at),
        }),
        _ => None,
    };
    Ok(Step {
        id: StepId(row.int(0)?),
        run: RunId(row.int(1)?),
        position: row.int(2)? as u32,
        stage: row.text(3)?,
        module: ModuleUse {
            name: row.text(4)?,
            version: row.text(5)?,
            args: row.json(6)?,
        },
        process: ProcessId(row.text(7)?),
        inputs,
        output_type,
        source: row.opt_text(9)?,
        key: row.opt_text(10)?.map(StepKey),
        started_at: Millis(row.int(11)?),
        ended,
    })
}

fn named_of(row: &Row) -> StoreResult<Named> {
    Ok(Named {
        space: NameSpace::parse(&row.text(0)?)?,
        name: row.text(1)?,
        seq: row.int(2)? as u64,
        snapshot: row.opt_int(3)?.map(SnapshotId),
        run: RunId(row.int(4)?),
        at: Millis(row.int(5)?),
    })
}

impl DatabaseRunLog {
    pub fn open(db: Arc<Database>) -> StoreResult<Self> {
        db.migrate("runlog", &migrations())?;
        Ok(DatabaseRunLog { db })
    }

    /// Steps from rows of `STEP_COLUMNS`, with their inputs.
    fn steps_of(&self, rows: Vec<Row>) -> StoreResult<Vec<Step>> {
        rows.iter()
            .map(|row| {
                let id = row.int(0)?;
                let inputs = self
                    .db
                    .rows(
                        "SELECT snapshot FROM step_inputs WHERE step = $1 ORDER BY position",
                        &[DbValue::Int(id)],
                    )?
                    .iter()
                    .map(|input| input.int(0).map(SnapshotId))
                    .collect::<Result<Vec<_>, _>>()?;
                step_of(row, inputs)
            })
            .collect()
    }

    fn one_step(&self, sql: &str, params: &[DbValue]) -> StoreResult<Option<Step>> {
        let rows = self.db.rows(sql, params)?;
        Ok(self.steps_of(rows)?.into_iter().next())
    }

    /// The process and source of each step, for the entries that copy them.
    fn step_facts(
        &self,
        steps: impl Iterator<Item = StepId>,
    ) -> StoreResult<BTreeMap<StepId, (String, String)>> {
        let mut facts = BTreeMap::new();
        for step in steps {
            if facts.contains_key(&step) {
                continue;
            }
            let row = self
                .db
                .row(
                    "SELECT process, source FROM steps WHERE id = $1",
                    &[DbValue::Int(step.0)],
                )?
                .ok_or_else(|| StoreError::invalid(format!("no step {}", step.0)))?;
            facts.insert(step, (row.text(0)?, row.opt_text(1)?.unwrap_or_default()));
        }
        Ok(facts)
    }
}

impl RunLog for DatabaseRunLog {
    fn start_run(&self, run: NewRun) -> StoreResult<Run> {
        let now = Millis::now();
        let row = self
            .db
            .row(
                &format!(
                    "INSERT INTO runs (command, config, plan, cause, host, user_name, started_at, heartbeat_at) \
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING {RUN_COLUMNS}"
                ),
                &[
                    run.command.into(),
                    run.config.map(|id| id.0).into(),
                    run.plan.map(|id| id.0).into(),
                    run.cause.map(|id| id.0).into(),
                    run.actor.host.into(),
                    run.actor.user.into(),
                    DbValue::Int(now.0),
                    DbValue::Int(now.0),
                ],
            )?
            .ok_or_else(|| StoreError::corrupt("a run was not recorded"))?;
        run_of(&row)
    }

    fn heartbeat(&self, run: RunId, progress: Option<Progress>) -> StoreResult<()> {
        let now = DbValue::Int(Millis::now().0);
        match progress {
            Some(progress) => self.db.execute(
                "UPDATE runs SET heartbeat_at = $1, progress = $2 WHERE id = $3",
                &[now, DbValue::Json(progress.to_json()), DbValue::Int(run.0)],
            )?,
            None => self.db.execute(
                "UPDATE runs SET heartbeat_at = $1 WHERE id = $2",
                &[now, DbValue::Int(run.0)],
            )?,
        };
        Ok(())
    }

    fn end_run(&self, run: RunId, end: RunEnd) -> StoreResult<()> {
        let now = DbValue::Int(Millis::now().0);
        self.db.execute(
            "UPDATE runs SET ended_at = $1, heartbeat_at = $1, outcome = $2 WHERE id = $3",
            &[now, end.as_str().into(), DbValue::Int(run.0)],
        )?;
        Ok(())
    }

    fn run(&self, id: RunId) -> StoreResult<Option<Run>> {
        self.db
            .row(
                &format!("SELECT {RUN_COLUMNS} FROM runs WHERE id = $1"),
                &[DbValue::Int(id.0)],
            )?
            .map(|row| run_of(&row))
            .transpose()
    }

    fn runs(&self, limit: usize) -> StoreResult<Vec<Run>> {
        self.db
            .rows(
                &format!("SELECT {RUN_COLUMNS} FROM runs ORDER BY id DESC LIMIT $1"),
                &[DbValue::from(limit as u64)],
            )?
            .iter()
            .map(run_of)
            .collect()
    }

    fn live_runs(&self, stale_after: Millis) -> StoreResult<Vec<Run>> {
        let since = Millis::now().0 - stale_after.0;
        self.db
            .rows(
                &format!(
                    "SELECT {RUN_COLUMNS} FROM runs WHERE ended_at IS NULL AND heartbeat_at >= $1 ORDER BY id"
                ),
                &[DbValue::Int(since)],
            )?
            .iter()
            .map(run_of)
            .collect()
    }

    fn start_step(&self, step: NewStep) -> StoreResult<Step> {
        let row = self
            .db
            .row(
                &format!(
                    "INSERT INTO steps (run, position, stage, module, module_version, args, process, output_type, \
                     source, step_key, started_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) \
                     RETURNING {STEP_COLUMNS}"
                ),
                &[
                    DbValue::Int(step.run.0),
                    DbValue::from(step.position),
                    step.stage.into(),
                    step.module.name.into(),
                    step.module.version.into(),
                    DbValue::Json(step.module.args),
                    step.process.0.into(),
                    step.output_type.canonical().into(),
                    step.source.into(),
                    step.key.map(|key| key.0).into(),
                    DbValue::Int(Millis::now().0),
                ],
            )?
            .ok_or_else(|| StoreError::corrupt("a step was not recorded"))?;
        let id = row.int(0)?;
        let inputs: Vec<Vec<DbValue>> = step
            .inputs
            .iter()
            .enumerate()
            .map(|(position, snapshot)| {
                vec![
                    DbValue::Int(id),
                    DbValue::from(position as u64),
                    DbValue::Int(snapshot.0),
                ]
            })
            .collect();
        self.db.insert_many(
            "step_inputs",
            &["step", "position", "snapshot"],
            &inputs,
            OnConflict::Ignore,
        )?;
        step_of(&row, step.inputs)
    }

    fn end_step(&self, step: StepId, end: StepEnd) -> StoreResult<()> {
        self.db.execute(
            "UPDATE steps SET ended_at = $1, outcome = $2, output = $3, degraded = $4, counts = $5, stats = $6 \
             WHERE id = $7",
            &[
                DbValue::Int(end.at.0),
                end.outcome.as_str().into(),
                end.output.map(|id| id.0).into(),
                end.degraded.into(),
                DbValue::Json(end.counts),
                DbValue::Json(end.stats),
                DbValue::Int(step.0),
            ],
        )?;
        Ok(())
    }

    fn step(&self, id: StepId) -> StoreResult<Option<Step>> {
        self.one_step(
            &format!("SELECT {STEP_COLUMNS} FROM steps WHERE id = $1"),
            &[DbValue::Int(id.0)],
        )
    }

    fn steps(&self, run: RunId) -> StoreResult<Vec<Step>> {
        let rows = self.db.rows(
            &format!("SELECT {STEP_COLUMNS} FROM steps WHERE run = $1 ORDER BY position, id"),
            &[DbValue::Int(run.0)],
        )?;
        self.steps_of(rows)
    }

    fn reusable(&self, key: &StepKey) -> StoreResult<Option<Step>> {
        self.one_step(
            &format!(
                "SELECT {STEP_COLUMNS} FROM steps WHERE step_key = $1 AND ended_at IS NOT NULL \
                 AND outcome <> 'failed' AND output IS NOT NULL ORDER BY id DESC LIMIT 1"
            ),
            &[key.0.as_str().into()],
        )
    }

    fn producer(&self, snapshot: SnapshotId) -> StoreResult<Option<Step>> {
        self.one_step(
            &format!(
                "SELECT {STEP_COLUMNS} FROM steps WHERE output = $1 AND outcome IN ('created', 'unchanged') \
                 ORDER BY id LIMIT 1"
            ),
            &[DbValue::Int(snapshot.0)],
        )
    }

    fn consumers(&self, snapshot: SnapshotId) -> StoreResult<Vec<Step>> {
        let columns: Vec<String> = STEP_COLUMNS
            .split(", ")
            .map(|column| format!("s.{column}"))
            .collect();
        let rows = self.db.rows(
            &format!(
                "SELECT DISTINCT {} FROM steps s JOIN step_inputs i ON i.step = s.id WHERE i.snapshot = $1 \
                 ORDER BY s.id",
                columns.join(", ")
            ),
            &[DbValue::Int(snapshot.0)],
        )?;
        self.steps_of(rows)
    }

    fn record(&self, entries: &[Entry]) -> StoreResult<()> {
        let facts = self.step_facts(entries.iter().filter_map(|entry| match entry {
            Entry::Produced { step, .. } | Entry::Observed { step, .. } => Some(*step),
            Entry::Failed { .. } | Entry::Purged { .. } => None,
        }))?;
        let now = Millis::now().0;
        let (mut produced, mut observed, mut failures, mut purged) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for entry in entries {
            match entry {
                Entry::Produced {
                    step,
                    input,
                    output,
                } => produced.push(vec![
                    DbValue::Int(step.0),
                    facts[step].0.as_str().into(),
                    input.0.as_str().into(),
                    output.0.as_str().into(),
                ]),
                Entry::Observed {
                    step,
                    name,
                    size,
                    modified,
                    object,
                } => observed.push(vec![
                    DbValue::Int(step.0),
                    facts[step].1.as_str().into(),
                    name.into(),
                    DbValue::from(*size),
                    DbValue::Int(modified.0),
                    object.as_ref().map(|id| id.0.as_str()).into(),
                    DbValue::Int(now),
                ]),
                Entry::Failed {
                    step,
                    name,
                    code,
                    message,
                } => {
                    failures.push(vec![
                        DbValue::Int(step.0),
                        name.into(),
                        code.into(),
                        message.into(),
                    ]);
                }
                Entry::Purged { run, object } => {
                    purged.push(vec![
                        DbValue::Int(run.0),
                        object.0.as_str().into(),
                        DbValue::Int(now),
                    ]);
                }
            }
        }
        self.db.insert_many(
            "produced",
            &["step", "process", "input", "output"],
            &produced,
            OnConflict::Ignore,
        )?;
        self.db.insert_many(
            "observed",
            &[
                "step",
                "source",
                "name",
                "size",
                "modified",
                "object",
                "recorded_at",
            ],
            &observed,
            OnConflict::Fail,
        )?;
        self.db.insert_many(
            "failures",
            &["step", "name", "code", "message"],
            &failures,
            OnConflict::Fail,
        )?;
        self.db.insert_many(
            "purged",
            &["run", "object", "purged_at"],
            &purged,
            OnConflict::Fail,
        )?;
        Ok(())
    }

    fn produced(&self, process: &ProcessId, input: &ObjectId) -> StoreResult<Vec<ObjectId>> {
        self.db
            .rows(
                "SELECT output FROM produced WHERE process = $1 AND input = $2 AND step = \
                 (SELECT MAX(step) FROM produced WHERE process = $1 AND input = $2) ORDER BY id",
                &[process.0.as_str().into(), input.0.as_str().into()],
            )?
            .into_iter()
            .map(|row| Ok(ObjectId(row.text(0)?)))
            .collect()
    }

    fn last_observed(&self, source: &str, name: &str) -> StoreResult<Option<Observation>> {
        self.db
            .row(
                "SELECT step, name, size, modified, object, recorded_at FROM observed \
                 WHERE source = $1 AND name = $2 ORDER BY recorded_at DESC, step DESC LIMIT 1",
                &[source.into(), name.into()],
            )?
            .map(|row| {
                Ok(Observation {
                    step: StepId(row.int(0)?),
                    name: row.text(1)?,
                    size: row.int(2)? as u64,
                    modified: Millis(row.int(3)?),
                    object: row.opt_text(4)?.map(ObjectId),
                    recorded_at: Millis(row.int(5)?),
                })
            })
            .transpose()
    }

    fn failures(&self, step: StepId) -> StoreResult<Vec<Failure>> {
        self.db
            .rows(
                "SELECT step, name, code, message FROM failures WHERE step = $1",
                &[DbValue::Int(step.0)],
            )?
            .iter()
            .map(|row| {
                Ok(Failure {
                    step: StepId(row.int(0)?),
                    name: row.text(1)?,
                    code: row.text(2)?,
                    message: row.text(3)?,
                })
            })
            .collect()
    }

    fn name(&self, space: &NameSpace, name: &str) -> StoreResult<Option<Named>> {
        self.db
            .row(
                &format!("SELECT {NAME_COLUMNS} FROM names WHERE space = $1 AND name = $2 ORDER BY seq DESC LIMIT 1"),
                &[space.key().into(), name.into()],
            )?
            .map(|row| named_of(&row))
            .transpose()
    }

    fn move_name(
        &self,
        space: &NameSpace,
        name: &str,
        expected: Option<u64>,
        to: Option<SnapshotId>,
        run: RunId,
    ) -> StoreResult<Named> {
        let current = self.name(space, name)?.map(|named| named.seq);
        if current != expected {
            return Err(StoreError::new(
                StoreErrorKind::Conflict,
                format!("the name {name} moved: expected {expected:?}, found {current:?}"),
            ));
        }
        let named = Named {
            space: space.clone(),
            name: name.to_owned(),
            seq: expected.unwrap_or(0) + 1,
            snapshot: to,
            run,
            at: Millis::now(),
        };
        let inserted = self.db.execute(
            &format!("INSERT INTO names ({NAME_COLUMNS}) VALUES ($1, $2, $3, $4, $5, $6)"),
            &[
                space.key().into(),
                name.into(),
                DbValue::from(named.seq),
                named.snapshot.map(|id| id.0).into(),
                DbValue::Int(run.0),
                DbValue::Int(named.at.0),
            ],
        );
        match inserted {
            Ok(_) => Ok(named),
            Err(error) if error.kind == DbErrorKind::Conflict => Err(StoreError::new(
                StoreErrorKind::Conflict,
                format!("the name {name} was moved by another run"),
            )),
            Err(error) => Err(error.into()),
        }
    }

    fn names(&self, space: &NameSpace) -> StoreResult<Vec<Named>> {
        self.db
            .rows(
                &format!(
                    "SELECT {NAME_COLUMNS} FROM names n WHERE space = $1 AND snapshot IS NOT NULL \
                     AND seq = (SELECT MAX(m.seq) FROM names m WHERE m.space = n.space AND m.name = n.name) \
                     ORDER BY name"
                ),
                &[space.key().into()],
            )?
            .iter()
            .map(named_of)
            .collect()
    }

    fn name_history(&self, space: &NameSpace, name: &str) -> StoreResult<Vec<Named>> {
        self.db
            .rows(
                &format!(
                    "SELECT {NAME_COLUMNS} FROM names WHERE space = $1 AND name = $2 ORDER BY seq"
                ),
                &[space.key().into(), name.into()],
            )?
            .iter()
            .map(named_of)
            .collect()
    }
}
