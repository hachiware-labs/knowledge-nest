//! Forward selection on the pinned dev build, followed by leave-one-out pruning.
use super::*;
use crate::eval_stage::{dataset, evaluation_cases, open_state};
use crate::index_stage::string_field;

// Avoid scoring a short variant for a query containing only a longer identifier
// or katakana word. Retrieval itself still uses the normal literal rules.
fn occurs(question: &str, term: &str) -> bool {
    let class = |c: char| match c {
        'ァ'..='ヺ' | 'ー' => 1,
        '一'..='龯' | '々' => 2,
        '_' | 'a'..='z' | 'A'..='Z' | '0'..='9' => 3,
        _ => 0,
    };
    let adjacent = |a: Option<char>, b: Option<char>| match (a, b) {
        (Some(x), Some(y)) => class(x) != 0 && class(x) == class(y),
        _ => false,
    };
    question.match_indices(term).any(|(i, _)| {
        !adjacent(question[..i].chars().next_back(), term.chars().next())
            && !adjacent(
                question[i + term.len()..].chars().next(),
                term.chars().next_back(),
            )
    })
}

struct Rule {
    field: &'static str,
    line: String,
    hits: usize,
}

fn ruleset(rules: &[Rule], selected: &[usize]) -> Value {
    let mut out = json!({});
    for field in ["canonicalize", "synonyms"] {
        let lines = selected
            .iter()
            .map(|&i| &rules[i])
            .filter(|r| r.field == field)
            .map(|r| r.line.as_str())
            .collect::<Vec<_>>();
        if !lines.is_empty() {
            out[field] = json!(lines.join("\n") + "\n");
        }
    }
    out
}

fn append(step: &mut Value, field: &str, rules: &str, project: &str) -> Result<(), CliError> {
    let args = &mut step["with"];
    let existing = if let Some(file) = args["dictionary_file"].as_str() {
        let old = crate::canonical::read_rules(&crate::node_path::resolve(project, file), field)
            .map_err(invalid)?;
        args.as_object_mut().unwrap().remove("dictionary_file");
        old
    } else {
        args[field].as_str().unwrap_or_default().to_string()
    };
    args[field] = json!(format!(
        "{}{}",
        if existing.is_empty() {
            String::new()
        } else {
            format!("{}\n", existing.trim_end())
        },
        rules
    ));
    Ok(())
}

fn configuration(base: &Value, dict: &Value, project: &str) -> Result<ConfigValue, CliError> {
    let mut config = base.clone();
    if let Some(rules) = dict["canonicalize"].as_str() {
        let step = config["index"]["modules"]
            .as_array_mut()
            .and_then(|a| a.iter_mut().find(|m| m["use"] == "index.keyword"))
            .ok_or_else(|| invalid("Spelling selection requires index.keyword."))?;
        append(step, "canonicalize", rules, project)?;
    }
    if let Some(rules) = dict["synonyms"].as_str() {
        let steps = config["search"]["modules"]
            .as_array_mut()
            .ok_or_else(|| invalid("Expected search.modules."))?;
        if let Some(step) = steps.iter_mut().find(|m| m["use"] == "query.expand") {
            append(step, "synonyms", rules, project)?;
        } else {
            let pos = steps
                .iter()
                .position(|m| m["use"] == "retrieval.keyword")
                .ok_or_else(|| invalid("Expansion requires keyword retrieval."))?;
            steps[pos]["use"] = json!("retrieval.multi_query");
            if steps[pos]["with"]["long_query"].is_null() {
                steps[pos]["with"]["long_query"] = json!("refuse");
            }
            steps[pos]["with"]["fusion"] = json!("rrf");
            let first = steps
                .iter()
                .position(|s| s["use"].as_str().is_some_and(|s| !s.starts_with("query.")))
                .unwrap_or(pos);
            steps.insert(
                first,
                json!({"use":"query.expand","with":{"strategy":"synonyms","synonyms":rules}}),
            );
        }
    }
    serde_json::from_value(config).map_err(|e| invalid(e.to_string()))
}

pub(super) fn select(
    reach: &Reach<'_>,
    parsed: &Parsed,
    project: &str,
    file: &str,
    say: &dyn Fn(&str),
) -> Result<(ConfigValue, String), CliError> {
    let output = reach.env.resolve(
        parsed
            .string("output")
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| invalid("Choose --output <new.yaml>."))?,
    );
    if Path::new(&output).exists() {
        return Err(invalid("Choose a new dictionary output file."));
    }
    let limit = parsed
        .string("limit")
        .unwrap_or("10")
        .parse::<usize>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| invalid("Expected a positive rule limit."))?;
    let source = crate::canonical::read_dictionary(&reach.env.resolve(file)).map_err(invalid)?;
    let name = parsed.string("name").unwrap_or("dictionary");
    if !plain_name(name) {
        return Err(invalid("Invalid optimization name."));
    }
    let path = parsed.string("config").map(|c| reach.env.resolve(c));
    let mut m = measure(
        "eval",
        &json!({}),
        project,
        Some(path.as_deref().unwrap_or(CONFIG)),
        name,
        reach,
    )?;
    let base: Value =
        serde_json::from_str(&m.base.to_js_json()).map_err(|e| invalid(e.to_string()))?;
    let selected = base["eval-data"]["use"]
        .as_str()
        .ok_or_else(|| invalid("Select dev evaluation data first."))?;
    let conn = open_state(&project_paths(project).state, true).map_err(CliError::from)?;
    let data = dataset(&conn, Some(selected)).map_err(CliError::from)?;
    m.data = Some(format!(
        "eval-data:{}",
        string_field(&data, "id").ok_or_else(|| invalid("Expected a dataset id."))?
    ));
    let nfkc = base["search"]["modules"].as_array().is_some_and(|steps| {
        steps
            .iter()
            .any(|s| s["use"] == "query.normalize" && s["with"]["unicode"] == "nfkc")
    });
    let questions: Vec<_> = evaluation_cases(&data, "dev", false)
        .into_iter()
        .filter_map(|c| string_field(c, "question"))
        .map(|q| {
            if nfkc {
                icu_normalizer::ComposingNormalizerBorrowed::new_nfkc()
                    .normalize(q)
                    .into_owned()
            } else {
                q.to_owned()
            }
        })
        .collect();
    if questions.is_empty() {
        return Err(invalid("No provided or reviewed dev questions."));
    }
    let mut rules = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for field in ["canonicalize", "synonyms"] {
        for line in string_field(&source, field)
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
        {
            let (a, b) = line
                .split_once("=>")
                .ok_or_else(|| invalid("Expected a => b."))?;
            let (a, b) = (a.trim(), b.trim());
            let line = format!("{a} => {b}");
            if !seen.insert((field, line.clone())) {
                continue;
            }
            let hits = questions
                .iter()
                .filter(|q| occurs(q, a) || (field == "canonicalize" && occurs(q, b)))
                .count();
            rules.push(Rule { field, line, hits });
        }
    }
    if rules.is_empty() {
        return Err(invalid("Empty dictionary."));
    }
    rules.sort_by_key(|r| std::cmp::Reverse(r.hits));
    let matched = rules.iter().take_while(|r| r.hits > 0).count();
    let metric = parsed.string("metric");
    if metric.is_some_and(|s| {
        !["ndcg@", "evidence_recall", "mrr@", "evidence_share@"]
            .iter()
            .any(|prefix| s.starts_with(prefix))
    }) {
        return Err(invalid(
            "Use a higher-is-better retrieval metric, such as ndcg@10.",
        ));
    }
    let mut trials = vec![];
    let mut cache = std::collections::BTreeMap::new();
    let mut main = metric.map(str::to_owned);
    let mut score = |ids: &[usize]| -> Result<(f64, f64, usize), CliError> {
        if let Some(&s) = cache.get(ids) {
            return Ok(s);
        }
        let dict = ruleset(&rules, ids);
        let n = trials.len();
        let cfg = configuration(&base, &dict, project)?;
        say(&format!("dictionary trial {n} ({} rules)", ids.len()));
        let result = m
            .evaluate(cfg, n, dict.get("canonicalize").map(|_| "index"))
            .map_err(invalid)?;
        let key = main.get_or_insert_with(|| {
            if result.values.contains_key("ndcg@10") {
                "ndcg@10".to_owned()
            } else {
                "evidence_recall@context".to_owned()
            }
        });
        let value = *result
            .values
            .get(key.as_str())
            .ok_or_else(|| invalid(format!("Missing dev metric {key}")))?;
        let recall = result
            .values
            .get("evidence_recall@context")
            .copied()
            .unwrap_or(0.);
        trials.push(json!({
            "number": n, "rules": ids, "score": value, "context_recall": recall,
            "report": result.report, "build": result.build,
        }));
        let item = (value, recall, n);
        cache.insert(ids.to_vec(), item);
        Ok(item)
    };
    let baseline = score(&[])?;
    let mut best = baseline;
    let mut kept = Vec::new();
    for i in 0..matched.min(limit) {
        kept.push(i);
        let next = score(&kept)?;
        if next.0 > best.0 + 1e-12 && next.1 + 1e-12 >= baseline.1 {
            best = next;
        } else {
            kept.pop();
        }
    }
    let mut i = 0;
    while i < kept.len() {
        let mut smaller = kept.clone();
        smaller.remove(i);
        let next = score(&smaller)?;
        if next.0 + 1e-12 >= best.0 && next.1 + 1e-12 >= baseline.1 {
            kept = smaller;
            best = next;
            i = 0;
        } else {
            i += 1;
        }
    }
    let selected = ruleset(&rules, &kept);
    let candidates = rules
        .iter()
        .take(matched.min(limit))
        .enumerate()
        .map(|(i, r)| {
            json!({
                "id": i,
                "field": r.field,
                "rule": r.line,
                "dev_matches": r.hits,
                "kept": kept.contains(&i),
            })
        })
        .collect::<Vec<_>>();
    let report = json!({
        "metric": main,
        "split": "dev",
        "dataset": m.data,
        "dev_cases": questions.len(),
        "total": rules.len(),
        "matched": matched,
        "tested": candidates.len(),
        "kept": kept.len(),
        "baseline": baseline.0,
        "best": best.0,
        "best_trial": best.2,
        "candidates": candidates,
        "trials": trials,
        "output": (!kept.is_empty()).then_some(&output),
    });
    let record = Path::new(&m.folder).join("dictionary.json");
    std::fs::write(record, format!("{report:#}\n")).map_err(|e| CliError::plain(e.to_string()))?;
    if !kept.is_empty() {
        let yaml = crate::yaml_emit::stringify(
            &serde_json::from_value(selected).map_err(|e| invalid(e.to_string()))?,
        );
        crate::cli_run::write_new_file(&output, &yaml)?;
    }
    let text = format!("{report:#}");
    Ok((
        serde_json::from_value(report).map_err(|e| invalid(e.to_string()))?,
        text,
    ))
}
