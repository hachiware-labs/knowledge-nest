//! Measures the search of Knowledge-Nest on the JMTEB retrieval tasks (tools/jmteb/README.md).
//!
//! jmteb-rust owns the tasks, the data and the scoring; this only wraps the shipped `nest` CLI in
//! a `Retriever`. For each task it makes a new project in a temporary folder, writes each
//! document as a `.txt` file in `docs/`, builds it with the given KnowledgeNestfile.yaml and
//! runs `nest search` for each query. The product is not linked; it is measured as users run it.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use jmteb_rust::evaluate::BoxError;
use jmteb_rust::observers::{JmtebFiles, Progress};
use jmteb_rust::{Doc, Evaluator, Loader, Results, Retriever, Task, get_tasks, get_tasks_of_stage};
use serde_json::{Value, json};

const USAGE: &str = "\
usage: knowledge-nest-jmteb --config <KnowledgeNestfile.yaml> [--config <file> ...] [options] [task ...]

Measures each configuration on the tasks (default: NLPJournalTitleAbsRetrieval.V2). The first
configuration is the base the others are compared with, query by query.

options:
  --config <file>     a KnowledgeNestfile.yaml to measure; repeat to compare
  --stage <n>         every task of a stage of jmteb-rust (1 or 2) instead of naming them
  --split <name>      the split of every task (default: the split JMTEB v2 reports)
  --top-k <n>         documents asked of each search (default: 100)
  --jobs <n>          searches run at once (default: the number of CPUs, at most 8)
  --nest <file>       the nest CLI: a .mjs file run with node, or an executable
                      (default: tools/rag/cli.mjs of this checkout)
  --output <dir>      where the results go (default: tools/jmteb/results)
  --cache-dir <dir>   the data cache of jmteb-rust (default: JMTEB_RUST_CACHE or the user cache)
  --offline           read the data from the cache only
  --keep              keep the temporary projects
";

/// The prefix of the temporary folder, checked before it is removed.
const TEMP_PREFIX: &str = "knowledge-nest-jmteb-";

struct Options {
    configs: Vec<PathBuf>,
    tasks: Vec<Task>,
    split: Option<String>,
    top_k: usize,
    jobs: usize,
    nest: Vec<String>,
    output: PathBuf,
    cache_dir: Option<PathBuf>,
    offline: bool,
    keep: bool,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), BoxError> {
    let Some(options) = parse(std::env::args().skip(1).collect())? else {
        print!("{USAGE}");
        return Ok(());
    };
    let temp = TempRoot::new(options.keep)?;
    let version = nest_version(&options.nest, &temp.path)?;
    eprintln!("{version}; projects in {}", temp.path.display());

    let mut runs: Vec<(String, Results)> = Vec::new();
    for (number, config) in options.configs.iter().enumerate() {
        let name = config.file_stem().map_or_else(
            || format!("config-{number}"),
            |stem| stem.to_string_lossy().into_owned(),
        );
        let output = options.output.join(&name);
        fs::create_dir_all(&output)?;
        let text =
            fs::read_to_string(config).map_err(|error| format!("{}: {error}", config.display()))?;
        fs::write(output.join("KnowledgeNestfile.yaml"), &text)?;

        let mut loader = match &options.cache_dir {
            Some(dir) => Loader::with_cache(dir),
            None => Loader::new()?,
        };
        loader = loader.offline(options.offline);
        let mut evaluator = Evaluator::new(options.tasks.clone())
            .source(loader)
            .top_k(options.top_k)
            .observe(Progress::stderr())
            .observe(JmtebFiles::new(&output));
        if let Some(split) = &options.split {
            evaluator = evaluator.split(split.clone());
        }
        let mut nest = Nest {
            command: options.nest.clone(),
            root: temp.path.clone(),
            config: text,
            name: format!("{number}-{name}"),
            jobs: options.jobs,
            keep: options.keep,
            project: None,
            ids: Vec::new(),
            runs: Vec::new(),
        };
        eprintln!("\n# {name} ({})", config.display());
        let results = evaluator.run(&mut nest)?;
        nest.finish();
        let report = json!({
            "config": config.display().to_string(),
            "nest_version": version,
            "top_k": options.top_k,
            "jobs": options.jobs,
            "tasks": nest.runs,
        });
        fs::write(
            output.join("knowledge-nest.json"),
            serde_json::to_string_pretty(&report)? + "\n",
        )?;
        // The scores and the first 10 documents of each query, to see which queries a change
        // helped or hurt.
        for task in &results.tasks {
            let mut lines = String::new();
            for query in &task.queries {
                lines.push_str(&serde_json::to_string(query)?);
                lines.push('\n');
            }
            fs::write(output.join(format!("{}.queries.jsonl", task.task)), lines)?;
        }
        println!("\n## {name}\n");
        print!("{}", results.table());
        println!();
        print!("{}", timing_table(&nest.runs));
        runs.push((name, results));
    }
    if runs.len() > 1 {
        println!("\n## Compared with {}\n", runs[0].0);
        print!("{}", comparison_table(&runs)?);
    }
    eprintln!("\nresults in {}", options.output.display());
    Ok(())
}

fn parse(args: Vec<String>) -> Result<Option<Options>, BoxError> {
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let mut options = Options {
        configs: Vec::new(),
        tasks: Vec::new(),
        split: None,
        top_k: 100,
        jobs: std::thread::available_parallelism().map_or(4, |n| n.get().min(8)),
        nest: Vec::new(),
        output: Path::new(env!("CARGO_MANIFEST_DIR")).join("results"),
        cache_dir: None,
        offline: false,
        keep: false,
    };
    let mut names: Vec<String> = Vec::new();
    let mut stage: Option<u8> = None;
    let mut nest: Option<PathBuf> = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} takes a value"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--config" => options.configs.push(PathBuf::from(value("--config")?)),
            "--stage" => stage = Some(value("--stage")?.parse().map_err(|_| "--stage is 1 or 2")?),
            "--split" => options.split = Some(value("--split")?),
            "--top-k" => options.top_k = positive("--top-k", &value("--top-k")?)?,
            "--jobs" => options.jobs = positive("--jobs", &value("--jobs")?)?,
            "--nest" => nest = Some(PathBuf::from(value("--nest")?)),
            "--output" => options.output = PathBuf::from(value("--output")?),
            "--cache-dir" => options.cache_dir = Some(PathBuf::from(value("--cache-dir")?)),
            "--offline" => options.offline = true,
            "--keep" => options.keep = true,
            other if other.starts_with('-') => return Err(format!("unknown option {other}").into()),
            name => names.push(name.to_owned()),
        }
    }
    if options.configs.is_empty() {
        return Err(format!("give at least one --config\n\n{USAGE}").into());
    }
    options.tasks = match (stage, names.is_empty()) {
        (Some(_), false) => return Err("give either --stage or task names".into()),
        (Some(stage), true) => get_tasks_of_stage(stage),
        (None, true) => get_tasks(&["NLPJournalTitleAbsRetrieval.V2"])?,
        (None, false) => get_tasks(&names.iter().map(String::as_str).collect::<Vec<_>>())?,
    };
    if options.tasks.is_empty() {
        return Err("no task to run".into());
    }
    let nest = nest.unwrap_or_else(|| checkout.join("tools").join("rag").join("cli.mjs"));
    let nest = canonical(&nest).map_err(|error| format!("{}: {error}", nest.display()))?;
    let nest = nest.to_string_lossy().into_owned();
    options.nest = if nest.ends_with(".mjs") || nest.ends_with(".js") {
        vec!["node".into(), nest]
    } else {
        vec![nest]
    };
    Ok(Some(options))
}

/// The absolute path without the `\\?\` prefix Windows adds, which node and messages do not need.
fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    let path = fs::canonicalize(path)?;
    Ok(
        match path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
            Some(plain) if !plain.starts_with("UNC\\") => PathBuf::from(plain),
            _ => path,
        },
    )
}

fn positive(name: &str, value: &str) -> Result<usize, BoxError> {
    value
        .parse::<usize>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| format!("{name} is a number above zero").into())
}

/// The temporary folder of a run, removed at the end unless `--keep` is given.
struct TempRoot {
    path: PathBuf,
    keep: bool,
}

impl TempRoot {
    fn new(keep: bool) -> Result<Self, BoxError> {
        let temp = canonical(&std::env::temp_dir())?;
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let path = temp.join(format!("{TEMP_PREFIX}{}-{stamp}", std::process::id()));
        fs::create_dir(&path)?;
        Ok(Self { path, keep })
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        if self.keep {
            eprintln!("kept {}", self.path.display());
            return;
        }
        remove_own(&self.path);
    }
}

/// Removes a folder only if it is one this tool made: a child of the temporary folder whose name
/// starts with the prefix, or a folder under one.
fn remove_own(path: &Path) {
    let Ok(temp) = canonical(&std::env::temp_dir()) else {
        return;
    };
    let own = path.ancestors().any(|ancestor| {
        ancestor.parent() == Some(temp.as_path())
            && ancestor
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(TEMP_PREFIX))
    });
    if own && let Err(error) = fs::remove_dir_all(path) {
        eprintln!("could not remove {}: {error}", path.display());
    }
}

/// Runs the nest CLI with `--json` and returns `data`, or the errors it reported.
fn nest(command: &[String], cwd: &Path, root: &Path, args: &[&str]) -> Result<Value, BoxError> {
    let result = nest_result(command, cwd, root, args)?;
    if result["status"] != "succeeded" {
        return Err(format!("nest {}: {}", args[0], result["errors"]).into());
    }
    Ok(result["data"].clone())
}

/// Runs the nest CLI with `--json` and returns what it printed, succeeded or not.
fn nest_result(
    command: &[String],
    cwd: &Path,
    root: &Path,
    args: &[&str],
) -> Result<Value, BoxError> {
    let output = Command::new(&command[0])
        .args(&command[1..])
        .args(args)
        .current_dir(cwd)
        // The global configuration of the user must not change what is measured: a file that does
        // not exist stands for none.
        .env(
            "KNOWLEDGE_NEST_GLOBAL_CONFIG",
            root.join("no-global-config.yaml"),
        )
        .output()
        .map_err(|error| format!("could not run {}: {error}", command.join(" ")))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let result: Value = serde_json::from_str(&stdout).map_err(|_| {
        format!(
            "nest {} did not print JSON (exit {}): {}{}",
            args[0],
            output.status,
            stdout.trim(),
            String::from_utf8_lossy(&output.stderr).trim()
        )
    })?;
    Ok(result)
}

/// Whether nest refused the query itself, such as one with more terms than the keyword search
/// takes. Such a query counts as one that found nothing: the system is measured as it is, and the
/// query is not shortened for it.
fn refused(result: &Value) -> bool {
    result["errors"].as_array().is_some_and(|errors| {
        !errors.is_empty()
            && errors
                .iter()
                .all(|error| error["code"] == "INVALID_ARGUMENT" && error["section"] == "search")
    })
}

fn nest_version(command: &[String], root: &Path) -> Result<String, BoxError> {
    let output = Command::new(&command[0])
        .args(&command[1..])
        .arg("--version")
        .current_dir(root)
        .env(
            "KNOWLEDGE_NEST_GLOBAL_CONFIG",
            root.join("no-global-config.yaml"),
        )
        .output()
        .map_err(|error| format!("could not run {}: {error}", command.join(" ")))?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Knowledge-Nest as a `Retriever`, through the nest CLI.
struct Nest {
    command: Vec<String>,
    root: PathBuf,
    config: String,
    name: String,
    jobs: usize,
    keep: bool,
    /// The project of the task being searched.
    project: Option<PathBuf>,
    /// The corpus ids, by the number in the file name of each document.
    ids: Vec<String>,
    /// What was measured of each task, for knowledge-nest.json.
    runs: Vec<Value>,
}

impl Nest {
    /// Removes the project of the last task, so that large tasks do not pile up on the disk.
    fn finish(&mut self) {
        if let Some(project) = self.project.take()
            && !self.keep
        {
            remove_own(&project);
        }
    }
}

impl Retriever for Nest {
    fn index(&mut self, task: &Task, documents: &[Doc<'_>]) -> Result<(), BoxError> {
        self.finish();
        let project = self.root.join(format!("{}-{}", self.name, task.name));
        nest(
            &self.command,
            &self.root,
            &self.root,
            &[
                "init",
                "rag",
                &project.to_string_lossy(),
                "--no-llm",
                "--no-embedding",
                "--json",
            ],
        )?;
        fs::write(project.join("KnowledgeNestfile.yaml"), &self.config)?;
        let docs = project.join("docs");
        fs::create_dir_all(&docs)?;
        // The ids become file names by their position: the ids of the data may hold any text.
        for (number, doc) in documents.iter().enumerate() {
            fs::write(docs.join(file_name(number)), doc.text)?;
        }
        let started = Instant::now();
        let build = nest(&self.command, &project, &self.root, &["build", "--json"])?;
        let seconds = started.elapsed().as_secs_f64();
        self.project = Some(project);
        self.runs.push(json!({
            "task": task.name,
            "documents": documents.len(),
            "build_seconds": seconds,
            "build": build,
            "search_ms": Value::Null,
        }));
        self.ids = documents.iter().map(|doc| doc.id.to_owned()).collect();
        Ok(())
    }

    fn search(&mut self, query: &str, k: usize) -> Result<Vec<String>, BoxError> {
        Ok(self.search_batch(&[query], k)?.remove(0))
    }

    fn search_batch(&mut self, queries: &[&str], k: usize) -> Result<Vec<Vec<String>>, BoxError> {
        let project = self.project.clone().ok_or("search before index")?;
        let next = AtomicUsize::new(0);
        // The documents found for each query, how long the search took in milliseconds, and the
        // message if nest refused the query.
        type Found = Option<(Vec<String>, f64, Option<String>)>;
        let found: Mutex<Vec<Found>> = Mutex::new(vec![None; queries.len()]);
        let failure: Mutex<Option<String>> = Mutex::new(None);
        let limit = k.to_string();
        std::thread::scope(|scope| {
            for _ in 0..self.jobs.min(queries.len()) {
                scope.spawn(|| {
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        if index >= queries.len() || failure.lock().unwrap().is_some() {
                            return;
                        }
                        let started = Instant::now();
                        let result = nest_result(
                            &self.command,
                            &project,
                            &self.root,
                            &["search", "--limit", &limit, "--json", "--", queries[index]],
                        )
                        .and_then(|result| {
                            if result["status"] == "succeeded" {
                                Ok((self.documents_of(&result["data"], k)?, None))
                            } else if refused(&result) {
                                let message = result["errors"][0]["message"].to_string();
                                Ok((Vec::new(), Some(message)))
                            } else {
                                Err(format!("nest search: {}", result["errors"]).into())
                            }
                        });
                        let ms = started.elapsed().as_secs_f64() * 1000.0;
                        match result {
                            Ok((ids, refusal)) => {
                                found.lock().unwrap()[index] = Some((ids, ms, refusal));
                            }
                            Err(error) => {
                                *failure.lock().unwrap() =
                                    Some(format!("query {:?}: {error}", queries[index]));
                            }
                        }
                    }
                });
            }
        });
        if let Some(failure) = failure.into_inner().unwrap() {
            return Err(failure.into());
        }
        let found: Vec<(Vec<String>, f64, Option<String>)> = found
            .into_inner()
            .unwrap()
            .into_iter()
            .map(Option::unwrap)
            .collect();
        let mut ms: Vec<f64> = found.iter().map(|(_, ms, _)| *ms).collect();
        let mut refusals: Vec<&str> = found
            .iter()
            .filter_map(|(_, _, refusal)| refusal.as_deref())
            .collect();
        let refused = refusals.len();
        if refused > 0 {
            eprintln!("{refused} queries refused by nest, counted as finding nothing");
        }
        refusals.sort_unstable();
        refusals.dedup();
        if let Some(run) = self.runs.last_mut() {
            run["search_ms"] = json!({
                "queries": ms.len(),
                "p50": percentile(&mut ms, 0.50),
                "p95": percentile(&mut ms, 0.95),
            });
            run["refused"] = json!({ "queries": refused, "messages": refusals });
        }
        Ok(found.into_iter().map(|(ids, _, _)| ids).collect())
    }
}

impl Nest {
    /// The corpus ids of the documents of the search results, best first, each once.
    fn documents_of(&self, data: &Value, k: usize) -> Result<Vec<String>, BoxError> {
        let results = data["results"]
            .as_array()
            .ok_or("the search returned no results array")?;
        let mut ids: Vec<String> = Vec::new();
        for result in results {
            let document = result["document_id"]
                .as_str()
                .ok_or("a search result has no document_id")?;
            let id = document_number(document)
                .and_then(|number| self.ids.get(number))
                .ok_or_else(|| format!("{document} is not a document of the task"))?;
            if !ids.contains(id) {
                ids.push(id.clone());
            }
            if ids.len() == k {
                break;
            }
        }
        Ok(ids)
    }
}

fn file_name(number: usize) -> String {
    format!("{number:06}.txt")
}

/// The position in the corpus of a document id of nest, such as `docs:000042.txt`.
fn document_number(document: &str) -> Option<usize> {
    let name = document.rsplit(['/', '\\', ':']).next()?;
    name.strip_suffix(".txt")?.parse().ok()
}

fn percentile(values: &mut [f64], at: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let rank = ((at * values.len() as f64).ceil() as usize).clamp(1, values.len());
    Some(values[rank - 1])
}

fn timing_table(runs: &[Value]) -> String {
    let mut out = String::from(
        "| Task | Documents | Build (s) | Search p50 (ms) | Search p95 (ms) | Refused queries |\n| --- | --- | --- | --- | --- | --- |\n",
    );
    for run in runs {
        let ms = |at: &str| {
            run["search_ms"][at]
                .as_f64()
                .map_or(String::new(), |ms| format!("{ms:.0}"))
        };
        let _ = writeln!(
            out,
            "| {} | {} | {:.1} | {} | {} | {} |",
            run["task"].as_str().unwrap_or_default(),
            run["documents"],
            run["build_seconds"].as_f64().unwrap_or_default(),
            ms("p50"),
            ms("p95"),
            run["refused"]["queries"].as_u64().unwrap_or_default(),
        );
    }
    out
}

/// nDCG@10 of each configuration against the first, on the same queries.
fn comparison_table(runs: &[(String, Results)]) -> Result<String, BoxError> {
    let mut out = String::from(
        "| Task | Configuration | nDCG@10 | Difference | 95% interval | Better / worse | Sign test p |\n| --- | --- | --- | --- | --- | --- | --- |\n",
    );
    let base = &runs[0].1;
    for (task_index, base_task) in base.tasks.iter().enumerate() {
        for (name, results) in &runs[1..] {
            let task = &results.tasks[task_index];
            let mut differences = Vec::with_capacity(task.queries.len());
            for (a, b) in base_task.queries.iter().zip(&task.queries) {
                if a.id != b.id {
                    return Err(
                        format!("{}: the queries are not in the same order", task.task).into(),
                    );
                }
                let score = |q: &jmteb_rust::QueryResult| {
                    q.scores.get("ndcg_at_10").copied().unwrap_or(0.0)
                };
                differences.push(score(b) - score(a));
            }
            let wins = differences.iter().filter(|d| **d > 0.0).count();
            let losses = differences.iter().filter(|d| **d < 0.0).count();
            let mean = differences.iter().sum::<f64>() / differences.len().max(1) as f64;
            let interval = confidence_interval(&differences)
                .map_or(String::new(), |(low, high)| {
                    format!("{low:+.4} – {high:+.4}")
                });
            let p = sign_test(wins, losses).map_or(String::new(), |p| format!("{p:.3}"));
            let _ = writeln!(
                out,
                "| {} | {name} | {:.5} | {mean:+.5} | {interval} | {wins} / {losses} | {p} |",
                task.task, task.main_score,
            );
        }
    }
    Ok(out)
}

/// A 95% interval of the mean difference from 1000 bootstrap draws of the queries, with the
/// seed and draws of `report compare` (src/eval_report.rs). `None` below five queries.
fn confidence_interval(differences: &[f64]) -> Option<(f64, f64)> {
    if differences.len() < 5 {
        return None;
    }
    let mut seed: u32 = 0x7254b13;
    let mut draws = Vec::with_capacity(1000);
    for _ in 0..1000 {
        let mut sum = 0.0;
        for _ in 0..differences.len() {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let index =
                (f64::from(seed) / 4_294_967_296.0 * differences.len() as f64).floor() as usize;
            sum += differences[index];
        }
        draws.push(sum / differences.len() as f64);
    }
    draws.sort_by(f64::total_cmp);
    Some((draws[25], draws[974]))
}

/// The two-sided p-value of the sign test, as `report compare` computes it. `None` when no
/// query differs.
fn sign_test(wins: usize, losses: usize) -> Option<f64> {
    let n = wins + losses;
    if n == 0 {
        return None;
    }
    let mut log_choose = 0.0;
    let mut tail = 0.0;
    for i in 0..=wins.min(losses) {
        if i > 0 {
            log_choose += ((n - i + 1) as f64).ln() - (i as f64).ln();
        }
        tail += (log_choose - n as f64 * std::f64::consts::LN_2).exp();
    }
    Some((2.0 * tail).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_nest_document_ids_back_to_positions() {
        assert_eq!(document_number("docs:000042.txt"), Some(42));
        assert_eq!(document_number("docs:sub/000007.txt"), Some(7));
        assert_eq!(
            document_number(&format!("docs:{}", file_name(123))),
            Some(123)
        );
        assert_eq!(document_number("docs:readme.md"), None);
    }

    #[test]
    fn counts_only_refused_queries_as_finding_nothing() {
        let error = |code: &str, section: &str| json!({ "status": "failed", "errors": [{ "code": code, "section": section }] });
        assert!(refused(&error("INVALID_ARGUMENT", "search")));
        assert!(!refused(&error("INVALID_ARGUMENT", "index")));
        assert!(!refused(&error("MODEL_UNAVAILABLE", "search")));
        assert!(!refused(&json!({ "status": "failed", "errors": [] })));
    }

    #[test]
    fn tests_signs_as_report_compare() {
        assert_eq!(sign_test(0, 0), None);
        assert_eq!(sign_test(1, 0), Some(1.0));
        assert!((sign_test(8, 2).unwrap() - 112.0 / 1024.0).abs() < 1e-12);
    }

    #[test]
    fn draws_no_interval_below_five_queries() {
        assert_eq!(confidence_interval(&[0.1, 0.2, 0.3, 0.4]), None);
        let (low, high) = confidence_interval(&[0.0, 0.1, 0.2, 0.3, 0.4, 0.5]).unwrap();
        assert!(low <= 0.25 && 0.25 <= high);
    }

    #[test]
    fn takes_the_nearest_rank_percentile() {
        let mut values = vec![5.0, 1.0, 3.0, 2.0, 4.0];
        assert_eq!(percentile(&mut values, 0.5), Some(3.0));
        assert_eq!(percentile(&mut values, 0.95), Some(5.0));
        assert_eq!(percentile(&mut [], 0.5), None);
    }
}
