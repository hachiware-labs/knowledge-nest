//! Read-only context and preflight for an agent writing an optimization instruction.
use super::*;
use crate::cli_project::validate_rag;
use crate::eval_stage::{dataset, evaluation_cases, open_state, primary_recall};
use crate::index_stage::{items, string_field, truthy};

fn output(value: Value) -> Result<(ConfigValue, String), CliError> {
    let text = format!("{value:#}");
    Ok((
        serde_json::from_value(value).map_err(|e| invalid(e.to_string()))?,
        text,
    ))
}

fn active(project: &str) -> Result<ConfigValue, CliError> {
    let path = crate::node_path::join(project, &[CONFIG]);
    let source = read(&path)?;
    let config = crate::yaml_config::parse_config(&source)
        .map_err(|e| invalid(e.message))?
        .value;
    if !matches!(
        config.get("init").and_then(|i| string_field(i, "type")),
        Some("rag" | "mcp")
    ) {
        return Err(invalid("Expected an MCP or RAG project made by nest init."));
    }
    Ok(config)
}

fn scores(settings: &ConfigValue) -> Vec<String> {
    let mut names = Vec::new();
    for at in items(settings.get("recall").and_then(|r| r.get("at"))) {
        names.push(format!(
            "evidence_recall@{}",
            crate::eval_stage::js_string(Some(at))
        ));
    }
    if !names.is_empty() {
        let first = primary_recall(&names);
        for kind in ["any", "all"] {
            names.push(first.replace("recall", &format!("recall_{kind}")));
        }
    }
    for at in items(settings.get("rank").and_then(|r| r.get("at"))) {
        let k = crate::eval_stage::js_string(Some(at));
        names.extend([format!("ndcg@{k}"), format!("mrr@{k}")]);
    }
    if truthy(settings.get("contextShare")) {
        names.push("evidence_share@context".into());
    }
    names
}

fn evaluation(
    project: &str,
    config: &ConfigValue,
    reference: Option<&str>,
) -> Result<Value, CliError> {
    let file = crate::node_path::join(project, &[CONFIG]);
    let checked = validate_rag(config, &file, &[]);
    if !checked.errors.is_empty() {
        return Err(invalid("Invalid project configuration.").with_diagnostics(checked.errors));
    }
    let settings = checked.eval_settings.unwrap_or_default();
    let selected =
        reference.or_else(|| config.get("eval-data").and_then(|d| string_field(d, "use")));
    let mut count = 0;
    if selected.is_some() {
        let connection = open_state(&project_paths(project).state, true).map_err(CliError::from)?;
        let data = dataset(&connection, selected).map_err(CliError::from)?;
        count = evaluation_cases(&data, "dev", truthy(settings.get("includeGenerated"))).len();
    }
    Ok(json!({"data":selected,"dev_cases":count,"metrics":scores(&settings)}))
}

// Keep free-form settings (including endpoints, credentials and synonyms) out of agent context.
pub(super) fn inspect(project: &str) -> Result<(ConfigValue, String), CliError> {
    let config = active(project)?;
    let evaluation = evaluation(project, &config, None)?;
    let paths = project_paths(project);
    let build = if Path::new(&paths.state).is_file() {
        current_build(&paths, false, None)?
    } else {
        None
    };
    let mut current = serde_json::Map::new();
    for section in ["transform", "index", "search"] {
        let mut steps = Vec::new();
        for step in items(config.get(section).and_then(|s| s.get("modules"))) {
            let Some(module) = string_field(step, "use").and_then(crate::registry::module) else {
                continue;
            };
            let mut args = serde_json::Map::new();
            for arg in &module.args {
                if let Some(value) = step.get("with").and_then(|v| v.get(arg.name))
                    && (matches!(value, ConfigValue::Number(_) | ConfigValue::Bool(_))
                        || matches!(arg.kind, crate::registry::Kind::Enum(_))
                        || arg.name == "model")
                {
                    args.insert(arg.name.into(), json!(value));
                }
            }
            let mut item = json!({"use":module.name,"with":args});
            for key in ["canonicalize", "synonyms"] {
                if let Some(rules) = step.get("with").and_then(|v| string_field(v, key)) {
                    item["rule_counts"][key] =
                        json!(rules.lines().filter(|line| !line.trim().is_empty()).count());
                }
            }
            if let Some(file) = step
                .get("with")
                .and_then(|v| string_field(v, "dictionary_file"))
            {
                let field = if module.name == "query.expand" {
                    "synonyms"
                } else {
                    "canonicalize"
                };
                let rules =
                    crate::canonical::read_rules(&crate::node_path::resolve(project, file), field)
                        .map_err(invalid)?;
                item["with"]["dictionary_file"] = json!(file);
                item["rule_counts"][field] =
                    json!(rules.lines().filter(|line| !line.trim().is_empty()).count());
            }
            steps.push(item);
        }
        current.insert(section.into(), Value::Array(steps));
    }
    let mut models = serde_json::Map::new();
    if let Some(ConfigValue::Object(entries)) = config.get("models") {
        for (name, model) in entries {
            models.insert(
                name.clone(),
                json!({"kind":model.get("kind"),"configured":truthy(model.get("model"))}),
            );
        }
    }
    let available: Vec<_> = crate::registry::modules()
        .iter()
        .filter(|m| matches!(m.stage, "transform" | "index" | "search"))
        .map(|m| {
            let mut info = json!(m);
            info["rebuild_from"] = if m.stage == "search" {
                Value::Null
            } else {
                json!(m.stage)
            };
            if info["args"].get("dictionary_file").is_some() {
                info["args"]["dictionary_file"]["description"] = json!("Project-relative YAML file. Use canonicalize for index modules and synonyms for query.expand, instead of the corresponding inline rules.");
            }
            match m.name {
                "index.vector" | "hannoy.index" => info["args"]["canonicalize"]["description"] = json!("Normalize documents and queries with the same rules before adding the model prefixes."),
                "index.keyword" => info["args"]["canonicalize"]["description"] = json!("One variant => canonical spelling per line. Applies to both indexed terms and keyword queries. Rebuild the keyword index."),
                "query.expand" => info["args"]["synonyms"]["description"] = json!("One source => alternative per line. Adds searches at query time with retrieval.multi_query."),
                _ => {}
            }
            info["suggested"] = match m.name {
                "chunk.length" => json!({"size":[400,800,1600]}),
                "query.feedback" => json!({"documents":[2,4],"terms":[2,5]}),
                "retrieval.bm25f" => json!({"k1":[0.8,1.2,1.8],"b":[0.3,0.75],"title_weight":[0,2,4]}),
                "retrieval.references" => json!({"kind":["any","call","import"]}),
                "fusion.weighted" => json!({}),
                "fusion.dynamic" => json!({"lexical_boost":[1,2,4]}),
                "rerank.code_locality" => json!({"lines":[1,5,10],"boost":[2,5]}),
                "context.code_focus" => json!({"radius":[1,4,8]}),
                "context.adaptive" => json!({"min_percent":[25,50],"full_at":[4,8]}),
                "retrieval.outline" => json!({"weight":[0.5,1,2]}),
                "query.expand" => json!({"terms":[3,5,9]}),
                "retrieval.multi_query" => json!({"k":[1,10],"original_weight":[1,4]}),
                "rerank.proximity" => json!({"window":[60,120,480],"boost":[2,5,15]}),
                "fusion.document" | "fusion.rrf" => json!({"k":[1,10,60]}),
                _ => json!({}),
            };
            info
        })
        .collect();
    output(
        json!({"project":{"type":config.get("init").and_then(|i| i.get("type")),"build_id":build.as_ref().and_then(|b|b.get("build_id"))},
        "current":current,"models":models,"evaluation":evaluation,"available_modules":available}),
    )
}

pub(super) fn check(
    mode: &str,
    source: &str,
    measures: &[BuildMeasure<'_>],
    goal: &Goal,
) -> Result<(ConfigValue, String), CliError> {
    let trials = crate::optimize::preview_grid(source).map_err(|e| invalid(e.to_string()))?;
    let mut metrics = Vec::new();
    let mut datasets = serde_json::Map::new();
    let mut active_configs = Vec::new();
    for m in measures {
        let config = active(&m.directory)?;
        let mut eval = evaluation(&m.directory, &config, m.data.as_deref())?;
        if m.pinpoint.is_some() {
            if let Some(names) = eval["metrics"].as_array_mut() {
                names.extend(pinpoint::NAMES.map(Value::from));
            }
        }
        if eval["dev_cases"] == 0 {
            return Err(invalid(format!(
                "{} needs evaluation data with dev cases.",
                m.name
            )));
        }
        for score in eval["metrics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            metrics.push(format!("{}.{score}", m.name));
        }
        datasets.insert(m.name.clone(), eval);
        active_configs.push(config);
    }
    for metric in goal.names() {
        if !metrics.iter().any(|s| s == metric) {
            return Err(invalid(format!(
                "Unknown goal metric {metric}. Available: {}",
                metrics.join(", ")
            )));
        }
    }
    let mut rows = Vec::new();
    let mut rebuilds = 0;
    for trial in trials.iter().filter(|t| t.state == State::Pending) {
        for (m, active) in measures.iter().zip(&active_configs) {
            let mut config = m.configuration(&trial.sections).map_err(invalid)?;
            if let Some(scores) = &m.pinpoint {
                scores.for_config(&config).map_err(invalid)?;
            }
            // eval --config pins evaluation settings to the active project.
            if let Some(settings) = active.get("eval") {
                set(&mut config, &["eval"], settings.clone());
            }
            let file = crate::node_path::join(&m.directory, &[CONFIG]);
            let checked = validate_rag(&config, &file, &[]);
            if !checked.errors.is_empty() {
                return Err(
                    invalid(format!("Invalid trial {:03} for {}.", trial.number, m.name))
                        .with_diagnostics(checked.errors),
                );
            }
            if let Some(settings) = &checked.eval_settings {
                crate::cli_run::check_recall_depth(
                    crate::cli_project::stage(&checked.plan, "search"),
                    settings,
                )
                .map_err(|e| {
                    invalid(format!(
                        "Trial {:03} for {}: {}",
                        trial.number, m.name, e.message
                    ))
                })?;
            }
        }
        let from = ["transform", "index"]
            .into_iter()
            .find(|stage| trial.sections.contains_key(*stage));
        if from.is_some() {
            rebuilds += measures.len();
        }
        rows.push(json!({"number":trial.number,"name":trial.name,"rebuild_from":from}));
    }
    let mut result = json!({"valid":true,"search":"grid","trial_count":rows.len(),"skipped":trials.len()-rows.len(),
        "max_evaluations":rows.len()*measures.len(),"max_rebuilds":rebuilds,"measures":datasets});
    if mode == "plan" {
        result["trials"] = Value::Array(rows);
    }
    output(result)
}
