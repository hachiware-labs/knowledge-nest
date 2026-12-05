//! The plan of the extract stage, from the modules of the configuration's `source` section
//! (docs/extract.md, section 5).
//!
//! ```text
//!  source.filesystem
//!  extract.select  -> loader A      one pair for each loader, in written order
//!  extract.select  -> loader B
//!  extract.collect                  all loaders' documents together
//! ```
//!
//! Written rules (`match`) come first, in written order; then the default rules of loaders
//! written without `match`; then, with `loader.auto`, the default rules of the built-in loaders.
//! For each file the first rule that matches decides the loader.

use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use super::filesystem::{self, Filesystem};
use super::{
    COLLECT, CollectStep, Loader, LoaderStep, Places, Rule, SELECT, SelectArgs, SelectStep,
    SourceStep, register_types,
};
use crate::framework::engine::{Input, ModuleRegistry, Plan, PlannedStep};
use crate::framework::types::TypeRegistry;

/// The stage name the plan's steps record.
pub const STAGE: &str = "source";
pub const AUTO: &str = "loader.auto";

/// Former names, which the new loaders replace.
const RENAMED: &[(&str, &str)] = &[
    ("loader.pdf", "loader.pdf.pdf_oxide"),
    ("loader.office", "loader.document.docling"),
    (
        "loader.ocr",
        "loader.ocr.oar_ocr or loader.ocr.lightonocr",
    ),
];

/// A loader as written, or as `loader.auto` adds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    /// Names the loader's step in the rules: `loader.text#1`.
    pub label: String,
    pub module: String,
    pub args: Value,
    /// The position of its step in the plan.
    pub step: usize,
}

pub struct Extract {
    pub plan: Plan,
    pub modules: ModuleRegistry,
    pub types: TypeRegistry,
    pub source: usize,
    pub collect: usize,
    pub loaders: Vec<Instance>,
}

struct Written {
    loader: Arc<dyn Loader>,
    args: Value,
    patterns: Vec<String>,
}

fn patterns(name: &str, value: Option<Value>) -> Result<Vec<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .into_iter()
            .map(|item| match item {
                Value::String(pattern) => Ok(pattern),
                _ => Err(format!("{name}.with.match is a list of patterns")),
            })
            .collect(),
        Some(_) => Err(format!("{name}.with.match is a list of patterns")),
    }
}

/// Builds the plan. `steps` are the modules of the `source` section with their arguments;
/// `skip_unsupported` turns `loader.auto`'s `unsupported: error` into `skip`.
pub fn build(
    steps: &[(String, Value)],
    project: &Path,
    loaders: Vec<Arc<dyn Loader>>,
    skip_unsupported: bool,
) -> Result<Extract, String> {
    let filesystem = Arc::new(Filesystem {
        project: project.to_path_buf(),
    });
    let mut source_args: Option<Value> = None;
    let mut auto: Option<Value> = None;
    let mut written: Vec<Written> = Vec::new();
    for (name, args) in steps {
        if let Some((_, new)) = RENAMED.iter().find(|(old, _)| old == name) {
            return Err(format!("{name} is a former name. Use {new}."));
        }
        match name.as_str() {
            filesystem::NAME => {
                if source_args.replace(args.clone()).is_some() {
                    return Err("More than one source.filesystem is not supported yet.".into());
                }
            }
            AUTO => {
                if args.get("ocr").and_then(Value::as_str) == Some("loader.ocr") {
                    return Err(
                        "loader.auto no longer takes ocr: loader.ocr. Write loader.ocr.oar_ocr or loader.ocr.lightonocr with match."
                            .into(),
                    );
                }
                auto = Some(args.clone());
            }
            _ => {
                let loader = loaders
                    .iter()
                    .find(|loader| loader.name() == name)
                    .ok_or_else(|| format!("{name} is not a loader"))?
                    .clone();
                let mut args = args.clone();
                let mut patterns_value = None;
                if let Value::Object(entries) = &mut args {
                    patterns_value = entries.remove("match");
                    // Failures of a loader go to the run log; loader.auto decides about files no
                    // loader takes.
                    entries.remove("unsupported");
                }
                let patterns = patterns(name, patterns_value)?;
                if patterns.is_empty() && loader.default_extensions().is_empty() {
                    return Err(format!("{name} has no default rule, so it needs match"));
                }
                let args = loader.prepare(&args)?;
                written.push(Written {
                    loader,
                    args,
                    patterns,
                });
            }
        }
    }
    let source_args = source_args.ok_or("The source section has no source.filesystem.")?;

    // The loaders that get steps: the written ones, then those loader.auto adds.
    let mut instances: Vec<(Arc<dyn Loader>, Value)> = written
        .iter()
        .map(|written| (written.loader.clone(), written.args.clone()))
        .collect();
    let label = |index: usize, loader: &dyn Loader| format!("{}#{}", loader.name(), index + 1);
    let mut rules: Vec<Rule> = Vec::new();
    for (index, written) in written.iter().enumerate() {
        if !written.patterns.is_empty() {
            rules.push(Rule {
                loader: label(index, written.loader.as_ref()),
                r#match: written.patterns.clone(),
                extensions: Vec::new(),
            });
        }
    }
    for (index, written) in written.iter().enumerate() {
        if written.patterns.is_empty() {
            rules.push(Rule {
                loader: label(index, written.loader.as_ref()),
                r#match: Vec::new(),
                extensions: extensions(written.loader.as_ref()),
            });
        }
    }
    if auto.is_some() {
        for loader in loaders.iter().filter(|loader| loader.in_auto()) {
            let index = match instances
                .iter()
                .position(|(written, _)| written.name() == loader.name())
            {
                Some(index) => index,
                None => {
                    instances.push((loader.clone(), Value::Null));
                    instances.len() - 1
                }
            };
            rules.push(Rule {
                loader: label(index, loader.as_ref()),
                r#match: Vec::new(),
                extensions: extensions(loader.as_ref()),
            });
        }
    }
    let unrouted = auto.as_ref().map(|args| {
        let unsupported = args
            .get("unsupported")
            .and_then(Value::as_str)
            .unwrap_or("error");
        if skip_unsupported {
            "skip".to_owned()
        } else {
            unsupported.to_owned()
        }
    });

    let mut places = Places::default();
    places.insert(filesystem::SOURCE, filesystem.folder(&source_args));
    let places = Arc::new(places);

    let mut plan = Plan::default();
    plan.steps.push(PlannedStep {
        stage: STAGE.into(),
        module: filesystem::NAME.into(),
        args: source_args,
        inputs: Vec::new(),
        source: Some(filesystem::SOURCE.into()),
        tag: None,
    });
    let mut placed = Vec::new();
    for (index, (loader, args)) in instances.iter().enumerate() {
        let select = SelectArgs {
            loader: label(index, loader.as_ref()),
            rules: rules.clone(),
            unrouted: if index == 0 { unrouted.clone() } else { None },
        };
        plan.steps.push(PlannedStep {
            stage: STAGE.into(),
            module: SELECT.into(),
            args: serde_json::to_value(&select).map_err(|error| error.to_string())?,
            inputs: vec![Input::Step(0)],
            source: None,
            tag: None,
        });
        plan.steps.push(PlannedStep {
            stage: STAGE.into(),
            module: loader.name().into(),
            args: args.clone(),
            inputs: vec![Input::Step(plan.steps.len() - 1)],
            source: None,
            tag: None,
        });
        placed.push(Instance {
            label: select.loader,
            module: loader.name().into(),
            args: args.clone(),
            step: plan.steps.len() - 1,
        });
    }
    plan.steps.push(PlannedStep {
        stage: STAGE.into(),
        module: COLLECT.into(),
        args: json!({}),
        inputs: placed
            .iter()
            .map(|instance| Input::Step(instance.step))
            .collect(),
        source: None,
        tag: None,
    });

    let mut modules = ModuleRegistry::new();
    modules.register(Arc::new(SourceStep(filesystem)));
    modules.register(Arc::new(SelectStep));
    modules.register(Arc::new(CollectStep));
    for loader in &loaders {
        modules.register(Arc::new(LoaderStep {
            loader: loader.clone(),
            places: places.clone(),
        }));
    }
    let mut types = TypeRegistry::new();
    register_types(&mut types);
    Ok(Extract {
        collect: plan.steps.len() - 1,
        plan,
        modules,
        types,
        source: 0,
        loaders: placed,
    })
}

fn extensions(loader: &dyn Loader) -> Vec<String> {
    loader
        .default_extensions()
        .iter()
        .map(|extension| (*extension).to_owned())
        .collect()
}

