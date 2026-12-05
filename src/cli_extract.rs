//! `nest source` on the framework (docs/extract.md): builds the extract plan from the `source`
//! section of the configuration, runs it on the project's storage (docs/framework.md, 11), and
//! reports the snapshots made and the files that were not read.

use std::path::Path;

use serde_json::{Value, json};

use crate::cli_args::Parsed;
use crate::cli_project::{CliError, Project, stage};
use crate::cli_tools::{CliEnv, LIGHTON_MODEL, OAR_OCR_VERSION, ocr_request};
use crate::config_value::ConfigValue;
use crate::framework::engine::{Engine, RunError, RunOptions};
use crate::framework::storage::{Storage, StorageConfig};
use crate::stages::extract::{loaders, plan};

fn json_of(value: &ConfigValue) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn config_of(value: Value) -> ConfigValue {
    serde_json::from_value(value).unwrap_or(ConfigValue::Null)
}

fn invalid(message: impl Into<String>) -> CliError {
    CliError::new(2, "INVALID_CONFIG", message)
}

fn failed(error: RunError) -> CliError {
    let exit = match error.code.as_str() {
        "BUSY" | "NAME_CONFLICT" => 4,
        "UNSUPPORTED" | "TYPE_MISMATCH" | "PLAN_INVALID" | "MODULE_UNKNOWN" => 2,
        _ => 1,
    };
    let mut message = error.message;
    if let Some(run) = error.run {
        message = format!("{message} ({run})");
    }
    CliError::new(exit, &error.code, message)
}

/// What the loaders need from this machine: the OCR the project prepared, if any.
fn prepared(env: &CliEnv, project: &Project) -> Result<loaders::Prepared, CliError> {
    let ocr = ocr_request(env, project.config.get("tools"))?;
    let lighton = match ocr.get("lighton") {
        Some(value) => Some(
            serde_json::from_value(json_of(value)).map_err(|error| invalid(error.to_string()))?,
        ),
        None => None,
    };
    Ok(loaders::Prepared {
        project: project.root.clone(),
        oar_ocr_home: ocr
            .get("ocrHome")
            .and_then(ConfigValue::as_str)
            .map(str::to_owned),
        oar_ocr_version: OAR_OCR_VERSION.to_owned(),
        lighton,
        lighton_model: LIGHTON_MODEL.to_owned(),
    })
}

pub fn run(env: &CliEnv, project: &Project, parsed: &Parsed) -> Result<ConfigValue, CliError> {
    let steps: Vec<(String, Value)> = stage(&project.plan, plan::STAGE)
        .iter()
        .map(|step| (step.module.name.to_owned(), json_of(&step.args)))
        .collect();
    let root = Path::new(&project.root);
    let extract = plan::build(
        &steps,
        root,
        loaders::builtin(prepared(env, project)?),
        parsed.flag("skip-unsupported"),
    )
    .map_err(invalid)?;
    let storage_config = StorageConfig::from_json(
        &project
            .config
            .get("storage")
            .map(json_of)
            .unwrap_or(Value::Null),
    )
    .map_err(|error| invalid(error.message))?;
    let storage = Storage::open(&storage_config, root)
        .map_err(|error| CliError::new(1, "STORAGE_UNAVAILABLE", error.message))?;
    let engine = Engine::new(&storage, extract.modules.clone(), extract.types.clone());

    let labels = |position: usize| {
        extract
            .loaders
            .iter()
            .enumerate()
            .find_map(|(index, instance)| {
                if instance.step == position {
                    Some(instance.label.clone())
                } else if instance.step == position + 1 {
                    Some(format!("for {}", extract.loaders[index].label))
                } else {
                    None
                }
            })
    };
    if parsed.flag("dry-run") {
        let planned = engine.validate(&extract.plan).map_err(failed)?;
        let steps: Vec<Value> = extract
            .plan
            .steps
            .iter()
            .zip(planned)
            .enumerate()
            .map(|(position, (step, ty))| {
                json!({
                    "position": position + 1,
                    "module": step.module,
                    "label": labels(position),
                    "output_type": ty.to_string(),
                })
            })
            .collect();
        return Ok(config_of(json!({ "dry_run": true, "steps": steps })));
    }

    let config = std::fs::read(&project.config_path).ok();
    let report = engine
        .run(
            &extract.plan,
            RunOptions {
                config,
                exclusive: true,
                ..RunOptions::new("source")
            },
        )
        .map_err(failed)?;
    let mut steps = Vec::new();
    let mut failures = Vec::new();
    for report in &report.steps {
        let step = storage
            .runs
            .step(report.step)
            .map_err(|error| CliError::new(1, "STORE", error.message))?;
        let counts = step
            .and_then(|step| step.ended)
            .map(|end| end.counts)
            .unwrap_or(Value::Null);
        steps.push(json!({
            "position": report.position + 1,
            "module": extract.plan.steps[report.position].module,
            "label": labels(report.position),
            "outcome": report.outcome.as_str(),
            "snapshot": report.output.id.0,
            "type": report.output.ty.to_string(),
            "count": report.output.count,
            "counts": counts,
        }));
        for failure in storage
            .runs
            .failures(report.step)
            .map_err(|error| CliError::new(1, "STORE", error.message))?
        {
            failures.push(json!({
                "name": failure.name,
                "code": failure.code,
                "message": failure.message,
            }));
        }
    }
    let snapshot = |position: usize| {
        let output = &report.steps[position].output;
        json!({ "snapshot": output.id.0, "count": output.count })
    };
    Ok(config_of(json!({
        "run": report.run.to_string(),
        "files": snapshot(extract.source),
        "documents": snapshot(extract.collect),
        "steps": steps,
        "failed": failures,
    })))
}
