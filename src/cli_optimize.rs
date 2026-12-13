//! `nest optimize` on a project made by `nest init` (docs/eval.md 12.2).
//!
//! Each measure pins its base build. Search trials reuse it; transform and index trials
//! build candidates from its saved stages. The trials are chosen as on the new store
//! (`crate::optimize::optimize_measured`); only how they are measured differs.
//!
//! Example: the instruction names `own: { data: default, split: dev }` and `mldr: { project:
//! ../mldr }`. Trial 001 writes `.knowledge-nest/trials/<name>/own-001.yaml` here and
//! `mldr-001.yaml` in ../mldr, each its project's configuration with the search of the trial, and
//! evaluates each project's current build with it. The two reports give `own.*` and `mldr.*`.

mod dictionary;
mod pinpoint;
mod preview;

use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::Cancellation;
use crate::cli_args::Parsed;
use crate::cli_project::{CliError, current_build, project_paths};
use crate::cli_run::{CliEvents, build_trial, evaluate_trial};
use crate::cli_tools::CliEnv;
use crate::config_value::ConfigValue;
use crate::measure::{Goal, Measure, Measurement, Trial};
use crate::optimize::{
    Measured, MeasuredEvent, MeasuredRequest, State, measured_instruction, measured_order,
    optimize_measured,
};
use crate::settings::{Step, plain_name, staged};

/// The configuration file of a project made by `nest init`.
const CONFIG: &str = "KnowledgeNestfile.yaml";

fn invalid(message: impl Into<String>) -> CliError {
    CliError::new(2, "INVALID_ARGUMENT", message)
}

fn read(path: &str) -> Result<String, CliError> {
    std::fs::read_to_string(path)
        .map_err(|error| invalid(format!("{path} cannot be read: {error}")))
}

/// Sets the value at `path` of a mapping, making the mappings on the way.
fn set(value: &mut ConfigValue, path: &[&str], new: ConfigValue) {
    let ConfigValue::Object(entries) = value else {
        *value = ConfigValue::Object(Vec::new());
        return set(value, path, new);
    };
    let Some((first, rest)) = path.split_first() else {
        return;
    };
    let at = match entries.iter().position(|(key, _)| key == first) {
        Some(at) => at,
        None => {
            entries.push(((*first).to_owned(), ConfigValue::Object(Vec::new())));
            entries.len() - 1
        }
    };
    if rest.is_empty() {
        entries[at].1 = new;
    } else {
        set(&mut entries[at].1, rest, new);
    }
}

/// The modules of a section in the form of a project made by `nest init`.
fn modules(steps: &[Step]) -> Result<ConfigValue, String> {
    let written: Vec<Value> = steps
        .iter()
        .map(|step| json!({ "use": step.name, "with": step.args }))
        .collect();
    serde_json::from_value(Value::Array(written)).map_err(|error| error.to_string())
}

/// What a measure needs to run `eval` as the command line does.
#[derive(Clone)]
struct Reach<'a> {
    env: &'a CliEnv,
    cancel: &'a Cancellation,
    events: Arc<dyn CliEvents>,
}

/// Scores the build of a project with the search of each trial.
struct BuildMeasure<'a> {
    name: String,
    /// The project.
    directory: String,
    /// Its configuration, which each trial changes.
    base: ConfigValue,
    pinpoint: Option<pinpoint::Scores>,
    data: Option<String>,
    split: String,
    build: String,
    /// Where the configuration files of the trials are written.
    folder: String,
    reach: Reach<'a>,
}

impl BuildMeasure<'_> {
    fn configuration(&self, sections: &crate::measure::Sections) -> Result<ConfigValue, String> {
        let mut config = self.base.clone();
        for (section, steps) in sections {
            set(&mut config, &[section, "modules"], modules(steps)?);
        }
        if let Some(data) = &self.data {
            set(
                &mut config,
                &["eval-data", "use"],
                ConfigValue::String(data.clone()),
            );
        }
        Ok(config)
    }
}

impl Measure for BuildMeasure<'_> {
    fn name(&self) -> &str {
        &self.name
    }

    fn measure(&mut self, trial: &Trial<'_>) -> Result<Measurement, String> {
        let config = self.configuration(trial.sections)?;
        let from = ["transform", "index"]
            .into_iter()
            .find(|name| trial.sections.contains_key(*name));
        self.evaluate(config, trial.number, from)
    }
}

impl BuildMeasure<'_> {
    fn evaluate(
        &self,
        config: ConfigValue,
        number: usize,
        from: Option<&str>,
    ) -> Result<Measurement, String> {
        std::fs::create_dir_all(&self.folder)
            .map_err(|error| format!("{} cannot be made: {error}", self.folder))?;
        let file = format!("{}/{}-{:03}.yaml", self.folder, self.name, number);
        std::fs::write(&file, crate::yaml_emit::stringify(&config))
            .map_err(|error| format!("{file} cannot be written: {error}"))?;
        let build = match from {
            Some(stage) => build_trial(
                self.reach.env,
                self.reach.cancel,
                self.reach.events.clone(),
                &self.directory,
                &file,
                &self.build,
                stage,
            )
            .map_err(|error| error.message)?,
            None => self.build.clone(),
        };
        let report = evaluate_trial(
            self.reach.env,
            self.reach.cancel,
            self.reach.events.clone(),
            &self.directory,
            &file,
            Some(&build),
            (&self.split, self.data.as_deref()),
        )
        .map_err(|error| error.message)?;
        let mut values: crate::measure::Values = match report.get("scores") {
            Some(ConfigValue::Object(scores)) => scores
                .iter()
                .filter_map(|(name, value)| match value {
                    ConfigValue::Number(value) => Some((name.clone(), *value)),
                    _ => None,
                })
                .collect(),
            _ => return Err("The report has no scores.".into()),
        };
        if let Some(saved) = &self.pinpoint {
            values.extend(saved.for_config(&config)?);
        }
        Ok(Measurement {
            values,
            build: Some(build),
            report: report
                .get("id")
                .and_then(ConfigValue::as_str)
                .map(str::to_owned),
        })
    }
}

/// A measure as the instruction writes it: `{ data, split, project, build }`.
fn measure<'a>(
    name: &str,
    written: &Value,
    main: &str,
    base: Option<&str>,
    folder: &str,
    reach: &Reach<'a>,
) -> Result<BuildMeasure<'a>, CliError> {
    if !plain_name(name) {
        return Err(invalid(format!(
            "The measure {name} is named with letters, digits, _, . and - only."
        )));
    }
    let Value::Object(fields) = written else {
        return Err(invalid(format!(
            "measure.{name} is a mapping of data, split, project and build."
        )));
    };
    if let Some(key) = fields
        .keys()
        .find(|key| !["data", "split", "project", "build", "pinpoint"].contains(&key.as_str()))
    {
        return Err(invalid(format!(
            "measure.{name} has no entry {key}. Use data, split, project, build and pinpoint."
        )));
    }
    let field = |key: &str| -> Result<Option<String>, CliError> {
        match fields.get(key) {
            None => Ok(None),
            Some(Value::String(value)) if !value.trim().is_empty() => Ok(Some(value.clone())),
            Some(_) => Err(invalid(format!("measure.{name}.{key} is text."))),
        }
    };
    let split = field("split")?.unwrap_or_else(|| "dev".into());
    if split != "dev" {
        return Err(invalid(format!(
            "measure.{name}.split is dev. An optimization does not look at test (docs/eval.md B9)."
        )));
    }
    let directory = match field("project")? {
        Some(project) => crate::node_path::resolve(main, &project),
        None => main.to_owned(),
    };
    let config = match (field("project")?, base) {
        (None, Some(base)) => crate::node_path::resolve(main, base),
        _ => crate::node_path::join(&directory, &[CONFIG]),
    };
    let text = read(&config)?;
    if staged(&text) {
        return Err(invalid(format!(
            "{config} is written as lists of modules for the new store. measure works with a project made by nest init."
        )));
    }
    let base = crate::yaml_config::parse_config(&text)
        .map_err(|error| invalid(format!("{config}: {}", error.message)))?
        .value;
    let build = current_build(&project_paths(&directory), true, field("build")?.as_deref())?
        .as_ref()
        .and_then(|build| build.get("build_id"))
        .and_then(ConfigValue::as_str)
        .map(str::to_owned)
        .ok_or_else(|| invalid(format!("No base build for {name}.")))?;
    Ok(BuildMeasure {
        name: name.to_owned(),
        folder: crate::node_path::join(&directory, &[".knowledge-nest", "trials", folder]),
        directory,
        base,
        pinpoint: field("pinpoint")?
            .map(|p| pinpoint::Scores::load(Path::new(&crate::node_path::resolve(main, &p))))
            .transpose()
            .map_err(invalid)?,
        data: field("data")?,
        split,
        build,
        reach: reach.clone(),
    })
}

/// What a trial was, as the record of the optimization keeps it.
fn recorded(trial: &Measured) -> Value {
    let (state, reason) = match &trial.state {
        State::Pending => ("pending", None),
        State::Evaluated => ("evaluated", None),
        State::Invalid(reason) => ("invalid", Some(reason)),
        State::Failed(reason) => ("failed", Some(reason)),
        State::Skipped(reason) => ("skipped", Some(reason)),
    };
    json!({
        "number": trial.number,
        "name": trial.name,
        "choices": trial.choices.iter().cloned().collect::<std::collections::BTreeMap<_, _>>(),
        "state": state,
        "reason": reason,
        "left_out": trial.left_out,
        "values": trial.values,
        "reports": trial.reports,
        "builds": trial.builds,
        "elapsed_ms": trial.elapsed_ms,
    })
}

/// The trials as lines to read: the ones the goal ranks, the best first, with the values it
/// reads; then the others, with the reason.
fn table(goal: &Goal, trials: &[Measured]) -> String {
    let mut order: Vec<&Measured> = trials.iter().collect();
    order.sort_by(|a, b| measured_order(goal, a, b));
    let mut lines = Vec::new();
    for trial in order {
        let head = format!("{:03} {}", trial.number, trial.name);
        let values = goal
            .names()
            .iter()
            .filter_map(|name| {
                trial
                    .values
                    .get(*name)
                    .map(|value| format!("{name} {value:.4}"))
            })
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(match (&trial.state, &trial.left_out) {
            (State::Evaluated, None) => format!("{head}\n      {values}"),
            (State::Evaluated, Some(reason)) => {
                format!("{head}\n      {values}\n      left out: {reason}")
            }
            (State::Failed(reason), _) => format!("{head}\n      failed: {reason}"),
            (State::Skipped(reason) | State::Invalid(reason), _) => {
                format!("{head}\n      not tried: {reason}")
            }
            (State::Pending, _) => format!("{head}\n      not tried"),
        });
    }
    lines.join("\n")
}

/// Runs `nest optimize` when the base configuration of the instruction belongs to a project made
/// by `nest init`. `None` when it is written for the new store, which optimizes it as before.
pub(crate) fn command(
    env: &CliEnv,
    cancel: &Cancellation,
    events: Arc<dyn CliEvents>,
    parsed: &Parsed,
    project: &str,
    say: &dyn Fn(&str),
) -> Result<Option<(ConfigValue, String)>, CliError> {
    if let [action, file] = parsed.positionals.as_slice()
        && action == "dictionary"
    {
        return dictionary::select(
            &Reach {
                env,
                cancel,
                events,
            },
            parsed,
            project,
            file,
            say,
        )
        .map(Some);
    }
    if ["output", "config", "limit", "metric"]
        .iter()
        .any(|k| parsed.value(k).is_some())
    {
        return Err(invalid(
            "These options require optimize dictionary <rules.yaml>.",
        ));
    }
    let (mode, file) = match parsed.positionals.as_slice() {
        [action] if action == "inspect" => {
            return preview::inspect(project).map(Some);
        }
        [action, file] if matches!(action.as_str(), "validate" | "plan") => {
            (Some(action.as_str()), file)
        }
        [file] => (None, file),
        _ => return Ok(None),
    };
    let source = match read(&env.resolve(file)) {
        Ok(source) => source,
        Err(error) if mode.is_some() => return Err(error),
        Err(_) => return Ok(None),
    };
    let instruction = match measured_instruction(&source) {
        Ok(instruction) => instruction,
        Err(error) if mode.is_some() => return Err(invalid(error.to_string())),
        Err(_) => return Ok(None),
    };
    let base = crate::node_path::resolve(project, &instruction.base);
    match std::fs::read_to_string(&base) {
        Ok(text) if !staged(&text) => {}
        _ if mode.is_some() => {
            return Err(invalid(format!(
                "Expected a nest init configuration at {base}."
            )));
        }
        _ => return Ok(None),
    }
    let stem = Path::new(file)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = parsed.string("name").unwrap_or(&stem).to_owned();
    if !plain_name(&name) {
        return Err(invalid(
            "The name of an optimization is letters, digits, _, . and -.",
        ));
    }
    let reach = Reach {
        env,
        cancel,
        events,
    };
    let mut measures = Vec::new();
    if instruction.measure.is_empty() {
        let mut written = serde_json::Map::new();
        if let Some(data) = &instruction.data {
            written.insert("data".into(), json!(data));
        }
        if let Some(split) = &instruction.split {
            written.insert("split".into(), json!(split));
        }
        measures.push(measure(
            "eval",
            &Value::Object(written),
            project,
            Some(&instruction.base),
            &name,
            &reach,
        )?);
    } else {
        for (measure_name, written) in &instruction.measure {
            measures.push(measure(
                measure_name,
                written,
                project,
                Some(&instruction.base),
                &name,
                &reach,
            )?);
        }
    }
    let goal = match &instruction.goal {
        Some(goal) => Goal::parse(goal).map_err(invalid)?,
        None => Goal::of(measures[0].name()),
    };
    if let Some(mode) = mode {
        return preview::check(mode, &source, &measures, &goal).map(Some);
    }
    let mut measures: Vec<Box<dyn Measure + '_>> = measures
        .into_iter()
        .map(|m| Box::new(m) as Box<dyn Measure>)
        .collect();
    let folder = crate::node_path::join(project, &[".knowledge-nest", "trials", &name]);
    let results = crate::node_path::join(&folder, &["results.json"]);
    let described: Vec<Value> = instruction
        .measure
        .iter()
        .map(|(name, written)| json!({ "name": name, "measure": written }))
        .collect();
    let record = |trials: &[Measured]| {
        let best = trials
            .iter()
            .filter(|trial| trial.ranked())
            .min_by(|a, b| measured_order(&goal, a, b));
        json!({
            "name": name,
            "best_trial": best.map(|trial| trial.number),
            "instruction": file,
            "base": instruction.base,
            "measures": described,
            "goal": {
                "main": goal.main,
                "tie": goal.tie,
                "keep": goal.keep.iter().map(|keep| json!({ "value": keep.value, "drop": keep.drop })).collect::<Vec<_>>(),
            },
            "trials": trials.iter().map(recorded).collect::<Vec<_>>(),
        })
    };
    let save = |trials: &[Measured]| -> Result<(), CliError> {
        std::fs::create_dir_all(&folder)
            .and_then(|_| std::fs::write(&results, format!("{:#}\n", record(trials))))
            .map_err(|error| CliError::plain(format!("Cannot save {results}: {error}")))
    };
    let mut progress = |event: &MeasuredEvent<'_>, trials: &[Measured]| match event {
        MeasuredEvent::Trial {
            number,
            position,
            total,
            name,
        } => say(&format!("[{position}/{total}] {number:03} {name}")),
        MeasuredEvent::Measure {
            measure,
            outcome: Ok(measurement),
        } => say(&format!(
            "      {measure}: {}",
            goal.names()
                .iter()
                .filter_map(|name| {
                    let value = name.strip_prefix(&format!("{measure}."))?;
                    measurement
                        .values
                        .get(value)
                        .map(|found| format!("{value} {found:.4}"))
                })
                .collect::<Vec<_>>()
                .join(", ")
        )),
        MeasuredEvent::Measure {
            measure,
            outcome: Err(reason),
        } => say(&format!("      {measure} failed: {reason}")),
        MeasuredEvent::Done { trial } => {
            if let Some(reason) = &trial.left_out {
                say(&format!("      left out: {reason}"));
            }
            let _ = save(trials);
        }
    };
    let trials = optimize_measured(
        &mut MeasuredRequest {
            instruction: &source,
            goal: &goal,
            progress: &mut progress,
        },
        &mut measures,
    )
    .map_err(|error| invalid(error.to_string()))?;
    save(&trials)?;
    let data: ConfigValue = serde_json::from_value(record(&trials))
        .map_err(|error| CliError::plain(error.to_string()))?;
    let text = format!("{}\nThe trials are in {results}.", table(&goal, &trials));
    Ok(Some((data, text)))
}
