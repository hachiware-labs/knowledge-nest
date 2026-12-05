//! The engine (docs/framework.md, 9.2 and 9.3): checks a plan by flowing types through the
//! modules, then runs its steps in order, taking whole steps and single items from earlier runs
//! where it can, and records each step in the run log. The order of writes is kept here: objects,
//! entries, the list and the snapshot, the end of the step, the end of the run, then names.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use super::module::{StepContext, StepError, StepModule, TYPE_MISMATCH};
use super::objects::ObjectStore;
use super::runlog::{
    Actor, ModuleUse, NameSpace, Named, NewRun, NewStep, Outcome, ProcessId, Progress, RunEnd,
    RunLog, StepEnd, StepKey,
};
use super::snapshots::{Snapshot, SnapshotStore, write_list};
use super::storage::Storage;
use super::types::{Type, TypeRegistry};
use super::{Millis, RunId, SnapshotId, StepId, StoreError, StoreErrorKind};

/// Where a planned step takes an input from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// The output of an earlier step of the plan, by its position.
    Step(usize),
    /// A snapshot that is already there.
    Snapshot(SnapshotId),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedStep {
    pub stage: String,
    pub module: String,
    pub args: Value,
    pub inputs: Vec<Input>,
    pub source: Option<String>,
    /// A tag to move to the step's output when the run succeeds.
    pub tag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    pub steps: Vec<PlannedStep>,
}

#[derive(Default, Clone)]
pub struct ModuleRegistry {
    modules: BTreeMap<String, Arc<dyn StepModule>>,
}

impl ModuleRegistry {
    pub fn new() -> Self {
        ModuleRegistry::default()
    }

    pub fn register(&mut self, module: Arc<dyn StepModule>) {
        self.modules.insert(module.name().to_owned(), module);
    }

    pub fn get(&self, name: &str) -> Option<&Arc<dyn StepModule>> {
        self.modules.get(name)
    }
}

/// How a run is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOptions {
    pub command: String,
    /// The bytes of the configuration file read, kept as an object.
    pub config: Option<Vec<u8>>,
    pub cause: Option<super::RunId>,
    pub actor: Actor,
    /// Refuse to start while a live run of the same command is there. A check, not a guarantee.
    pub exclusive: bool,
}

impl RunOptions {
    pub fn new(command: &str) -> Self {
        RunOptions {
            command: command.to_owned(),
            config: None,
            cause: None,
            actor: Actor::current(),
            exclusive: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepReport {
    pub step: StepId,
    pub position: usize,
    pub outcome: Outcome,
    pub output: Snapshot,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunReport {
    pub run: RunId,
    pub steps: Vec<StepReport>,
    pub names: Vec<Named>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunError {
    pub code: String,
    pub message: String,
    pub run: Option<RunId>,
    /// The position in the plan of the step that failed.
    pub position: Option<usize>,
}

impl RunError {
    fn new(code: &str, message: impl Into<String>) -> Self {
        RunError {
            code: code.to_owned(),
            message: message.into(),
            run: None,
            position: None,
        }
    }

    fn at(mut self, position: usize) -> Self {
        self.position = Some(position);
        self
    }

    fn step(position: usize, error: StepError) -> Self {
        RunError {
            code: error.code,
            message: error.message,
            run: None,
            position: Some(position),
        }
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)?;
        if let Some(position) = self.position {
            write!(f, " (step {})", position + 1)?;
        }
        Ok(())
    }
}

impl std::error::Error for RunError {}

impl From<StoreError> for RunError {
    fn from(error: StoreError) -> Self {
        let code = if error.kind == StoreErrorKind::Busy {
            "BUSY"
        } else {
            "STORE"
        };
        RunError::new(code, error.message)
    }
}

pub struct Engine {
    objects: Arc<dyn ObjectStore>,
    snapshots: Arc<dyn SnapshotStore>,
    runs: Arc<dyn RunLog>,
    modules: ModuleRegistry,
    types: TypeRegistry,
    /// How often a running run sends a heartbeat.
    pub heartbeat_every: Duration,
    /// How old a heartbeat may be for its run to count as live.
    pub stale_after: Duration,
}

impl Engine {
    pub fn new(storage: &Storage, modules: ModuleRegistry, types: TypeRegistry) -> Self {
        Engine {
            objects: storage.objects.clone(),
            snapshots: storage.snapshots.clone(),
            runs: storage.runs.clone(),
            modules,
            types,
            heartbeat_every: Duration::from_secs(5),
            stale_after: Duration::from_secs(30),
        }
    }

    fn module(&self, position: usize, name: &str) -> Result<&Arc<dyn StepModule>, RunError> {
        self.modules.get(name).ok_or_else(|| {
            RunError::new("MODULE_UNKNOWN", format!("no module is named {name}")).at(position)
        })
    }

    /// The planned output type of each step, from flowing the input types through the modules.
    /// Stops at the first step whose inputs do not fit.
    pub fn validate(&self, plan: &Plan) -> Result<Vec<Type>, RunError> {
        let mut planned: Vec<Type> = Vec::with_capacity(plan.steps.len());
        for (position, step) in plan.steps.iter().enumerate() {
            let module = self.module(position, &step.module)?;
            let mut inputs = Vec::with_capacity(step.inputs.len());
            for input in &step.inputs {
                inputs.push(match input {
                    Input::Step(from) if *from < position => planned[*from].clone(),
                    Input::Step(from) => {
                        return Err(RunError::new(
                            "PLAN_INVALID",
                            format!(
                                "step {} takes the output of step {}, which is not before it",
                                position + 1,
                                from + 1
                            ),
                        )
                        .at(position));
                    }
                    Input::Snapshot(id) => {
                        self.snapshots
                            .get(*id)?
                            .ok_or_else(|| {
                                RunError::new("PLAN_INVALID", format!("no snapshot {id}"))
                                    .at(position)
                            })?
                            .ty
                    }
                });
            }
            let ty = self.output_type(position, module.as_ref(), &inputs, &step.args)?;
            planned.push(ty);
        }
        Ok(planned)
    }

    fn output_type(
        &self,
        position: usize,
        module: &dyn StepModule,
        inputs: &[Type],
        args: &Value,
    ) -> Result<Type, RunError> {
        let refs: Vec<&Type> = inputs.iter().collect();
        let ty = module
            .output_type(&refs, args)
            .map_err(|error| RunError::step(position, error))?;
        self.types.check(&ty, true).map_err(|error| {
            RunError::new("TYPE_INVALID", format!("{}: {error}", module.name())).at(position)
        })?;
        Ok(ty)
    }

    /// Runs the plan and records it. On failure the run and the failed step are recorded as
    /// failed; what the steps before it made stays, for the next run to take.
    pub fn run(&self, plan: &Plan, options: RunOptions) -> Result<RunReport, RunError> {
        let planned = self.validate(plan)?;
        if options.exclusive {
            let stale = Millis(self.stale_after.as_millis() as i64);
            if let Some(live) = self
                .runs
                .live_runs(stale)?
                .into_iter()
                .find(|run| run.command == options.command)
            {
                return Err(RunError::new(
                    "BUSY",
                    format!(
                        "{} of {} by {} on {} is still running",
                        live.id, live.command, live.actor.user, live.actor.host
                    ),
                ));
            }
        }
        let config = options
            .config
            .as_deref()
            .map(|bytes| self.objects.put(bytes))
            .transpose()?;
        let plan_object = self
            .objects
            .put(plan_json(plan, &planned).to_string().as_bytes())?;
        let run = self.runs.start_run(NewRun {
            command: options.command,
            config,
            plan: Some(plan_object),
            cause: options.cause,
            actor: options.actor,
        })?;
        let progress = Mutex::new(None);
        let result = thread::scope(|scope| {
            let (stop, stopped) = mpsc::channel::<()>();
            let runs = self.runs.as_ref();
            let every = self.heartbeat_every;
            let shared = &progress;
            scope.spawn(move || {
                while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(every) {
                    let now = *shared
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let _ = runs.heartbeat(run.id, now);
                }
            });
            let result = self.run_steps(run.id, plan, &planned, &progress);
            drop(stop);
            result
        });
        let steps = match result {
            Ok(steps) => steps,
            Err(mut error) => {
                let _ = self.runs.end_run(run.id, RunEnd::Failed);
                error.run = Some(run.id);
                return Err(error);
            }
        };
        self.runs.end_run(run.id, RunEnd::Succeeded)?;
        let names = self.move_tags(run.id, plan, &steps).map_err(|mut error| {
            error.run = Some(run.id);
            error
        })?;
        Ok(RunReport {
            run: run.id,
            steps,
            names,
        })
    }

    fn run_steps(
        &self,
        run: RunId,
        plan: &Plan,
        planned: &[Type],
        progress: &Mutex<Option<Progress>>,
    ) -> Result<Vec<StepReport>, RunError> {
        let mut reports: Vec<StepReport> = Vec::with_capacity(plan.steps.len());
        for (position, step) in plan.steps.iter().enumerate() {
            let module = self.module(position, &step.module)?;
            let mut inputs = Vec::with_capacity(step.inputs.len());
            for input in &step.inputs {
                inputs.push(match input {
                    Input::Step(from) => reports[*from].output.clone(),
                    Input::Snapshot(id) => self.snapshots.get(*id)?.ok_or_else(|| {
                        RunError::new("PLAN_INVALID", format!("no snapshot {id}")).at(position)
                    })?,
                });
            }
            // The real inputs may decide more than the plan did.
            let input_types: Vec<Type> = inputs.iter().map(|input| input.ty.clone()).collect();
            let output_type =
                self.output_type(position, module.as_ref(), &input_types, &step.args)?;
            if !output_type.fits(&planned[position]) {
                return Err(RunError::new(
                    TYPE_MISMATCH,
                    format!(
                        "{} now makes {output_type}, not the planned {}",
                        module.name(),
                        planned[position]
                    ),
                )
                .at(position));
            }
            let module_use = ModuleUse {
                name: module.name().to_owned(),
                version: module.version().to_owned(),
                args: step.args.clone(),
            };
            let process = ProcessId::of(&module_use);
            let ids: Vec<SnapshotId> = inputs.iter().map(|input| input.id).collect();
            let key = (!module.external()).then(|| StepKey::of(&process, &ids));
            let started = self.runs.start_step(NewStep {
                run,
                position: position as u32,
                stage: step.stage.clone(),
                module: module_use,
                process: process.clone(),
                inputs: ids,
                output_type: output_type.clone(),
                source: step.source.clone(),
                key: key.clone(),
            })?;
            *progress
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Progress {
                step: started.id,
                done: 0,
                total: None,
            });

            if let Some(report) =
                self.reuse_step(position, started.id, key.as_ref(), &output_type)?
            {
                reports.push(report);
                continue;
            }

            let mut cx = StepContext::new(
                self.objects.as_ref(),
                self.snapshots.as_ref(),
                self.runs.as_ref(),
                started.id,
                process,
                step.source.clone(),
                progress,
            );
            let made = module.run(&inputs, &step.args, &mut cx).and_then(|output| {
                if !output.ty.fills(&output_type) {
                    return Err(StepError::new(
                        TYPE_MISMATCH,
                        format!(
                            "{} made {}, not the planned {output_type}",
                            module.name(),
                            output.ty
                        ),
                    ));
                }
                self.types
                    .check(&output.ty, false)
                    .map_err(|error| StepError::new("TYPE_INVALID", error.to_string()))?;
                Ok(output)
            });
            let flushed = cx.flush();
            let output = match (made, flushed) {
                (Ok(output), Ok(())) => output,
                (Err(error), _) => {
                    self.fail_step(started.id)?;
                    return Err(RunError::step(position, error));
                }
                (Ok(_), Err(error)) => {
                    self.fail_step(started.id)?;
                    return Err(RunError::from(error).at(position));
                }
            };
            let list = write_list(self.objects.as_ref(), &output.items)?;
            let (snapshot, new) =
                self.snapshots
                    .create(&output.ty, &list, output.items.len() as u64)?;
            let outcome = if new {
                Outcome::Created
            } else {
                Outcome::Unchanged
            };
            self.runs.end_step(
                started.id,
                StepEnd {
                    outcome,
                    output: Some(snapshot.id),
                    degraded: output.degraded,
                    counts: output.counts,
                    stats: output.stats,
                    at: Millis::now(),
                },
            )?;
            reports.push(StepReport {
                step: started.id,
                position,
                outcome,
                output: snapshot,
            });
        }
        Ok(reports)
    }

    /// Ends the step as `Reused` when an earlier step of the same key made an output that is
    /// still there and fits.
    fn reuse_step(
        &self,
        position: usize,
        step: StepId,
        key: Option<&StepKey>,
        output_type: &Type,
    ) -> Result<Option<StepReport>, RunError> {
        let Some(key) = key else { return Ok(None) };
        let Some(earlier) = self.runs.reusable(key)? else {
            return Ok(None);
        };
        let Some(end) = earlier.ended else {
            return Ok(None);
        };
        let Some(output) = end
            .output
            .map(|id| self.snapshots.get(id))
            .transpose()?
            .flatten()
        else {
            return Ok(None);
        };
        if !output.ty.fills(output_type) {
            return Ok(None);
        }
        self.runs.end_step(
            step,
            StepEnd {
                outcome: Outcome::Reused,
                output: Some(output.id),
                degraded: end.degraded,
                counts: end.counts,
                stats: end.stats,
                at: Millis::now(),
            },
        )?;
        Ok(Some(StepReport {
            step,
            position,
            outcome: Outcome::Reused,
            output,
        }))
    }

    fn fail_step(&self, step: StepId) -> Result<(), RunError> {
        self.runs.end_step(
            step,
            StepEnd {
                outcome: Outcome::Failed,
                output: None,
                degraded: false,
                counts: Value::Null,
                stats: Value::Null,
                at: Millis::now(),
            },
        )?;
        Ok(())
    }

    /// Moves each step's tag to its output, in the space of the output's type.
    fn move_tags(
        &self,
        run: RunId,
        plan: &Plan,
        steps: &[StepReport],
    ) -> Result<Vec<Named>, RunError> {
        let mut names = Vec::new();
        for (step, report) in plan.steps.iter().zip(steps) {
            let Some(tag) = &step.tag else { continue };
            let space = NameSpace::Tag {
                type_name: report.output.ty.name.clone(),
            };
            let mut attempt = 0;
            loop {
                attempt += 1;
                let current = self.runs.name(&space, tag)?.map(|named| named.seq);
                match self
                    .runs
                    .move_name(&space, tag, current, Some(report.output.id), run)
                {
                    Ok(named) => {
                        names.push(named);
                        break;
                    }
                    Err(error) if error.kind == StoreErrorKind::Conflict && attempt < 3 => continue,
                    Err(error) => {
                        return Err(
                            RunError::new("NAME_CONFLICT", error.message).at(report.position)
                        );
                    }
                }
            }
        }
        Ok(names)
    }
}

/// The plan as kept for the run: each step with its planned type.
fn plan_json(plan: &Plan, planned: &[Type]) -> Value {
    let steps: Vec<Value> = plan
        .steps
        .iter()
        .zip(planned)
        .map(|(step, ty)| {
            let inputs: Vec<Value> = step
                .inputs
                .iter()
                .map(|input| match input {
                    Input::Step(position) => json!({ "step": position }),
                    Input::Snapshot(id) => json!({ "snapshot": id.0 }),
                })
                .collect();
            json!({
                "stage": step.stage,
                "module": step.module,
                "args": step.args,
                "inputs": inputs,
                "output_type": ty.canonical(),
                "source": step.source,
                "tag": step.tag,
            })
        })
        .collect();
    json!({ "steps": steps })
}
