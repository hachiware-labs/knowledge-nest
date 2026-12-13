//! Measures the search of Knowledge-Nest with pinpoint-bench (docs/eval.md, 7.3): how little
//! tool output an agent needs to find the code an issue must fix, compared task by task with the
//! file search an agent uses by default.
//!
//! The tool is the one `nest serve` gives an agent: for each task, a new project is made over the
//! checked-out repository with `nest init mcp --code` (docs/code.md 7), built with `nest build`,
//! and served over MCP on standard input and output. The tools are the ones serve lists, with their descriptions, as an agent sees them.
//! Only their names change: `knowledge.search` becomes `knowledge_search`, since the APIs of
//! models take no `.` in the name of a tool.
//!
//! ```sh
//! npm run build
//! cargo run --release --example pinpoint -- core:smoke target/bench/pinpoint \
//!   --provider responses --model gpt-6-luna
//! ```
//!
//! The task set must be installed once (`pinpoint-bench datasets add core`, or `--add-core`).
//! The model is paid by the user: the number of solves is printed before the run.

#[path = "pinpoint/chat_agent.rs"]
mod chat_agent;
#[path = "pinpoint/rejudge.rs"]
mod rejudge;
#[path = "pinpoint/replay.rs"]
mod replay;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use chat_agent::{ChatAgent, OPTIONS, take_option};
use pinpoint_bench::catalog::{self, CORE};
use pinpoint_bench::{
    Datasets, Error, ErrorKind, FILE_SEARCH_VERSION, FileSearch, JsonlTasks, McpTool, Repos,
    Result, Runner, TaskSource, ToolDefinition, ToolOutput, cache_dir,
};
use rejudge::{Judges, rejudge_folder};
use serde_json::{Value, json};

/// The version of this tool, for `run.json`. It changes with what the tool does around serve.
const VERSION: &str = "11";

/// The prefix of the folders of the projects, checked before one is removed.
const PROJECT_PREFIX: &str = "task-";

const HELP: &str = "\
usage: pinpoint [SET] [OUTPUT] [options]

  SET                          the task set (default: core:smoke), or a task file as
                               file:<path>
  OUTPUT                       the folder of the results (default: target/bench/pinpoint)
  --nest-only                  solve only with Knowledge-Nest (no baseline or tool set)
  --runs N                     solves of each task (default: 1)
  --config FILE                a KnowledgeNestfile.yaml for the projects, in place of the one
                               `nest init mcp` writes; ${REPO} in it is the repository
  --nest FILE                  the nest CLI: a .mjs file run with node, or an executable
                               (default: tools/rag/cli.mjs of this checkout)
  --add-core                   install the task sets of core that are missing first
  --diagnose TRANSCRIPTS       print per-hunk reach and submission diagnostics as JSONL
                               for saved, within-budget runs (including replay)
  --rejudge                    score the results in OUTPUT again, without solving (docs/eval.md
                               7.3); no model is called
  --replay FROM                send the calls of the Knowledge-Nest tools in the results in
                               FROM again to the tool as it is now, and score the runs with
                               the new results into OUTPUT (docs/code.md 8.1); no model is
                               called";

/// The tools and sets, the baseline first.
const TOOLS: [&str; 3] = [
    "file-search",
    "knowledge-nest",
    "file-search+knowledge-nest",
];

fn main() -> std::process::ExitCode {
    chat_agent::exit(run())
}

/// The tasks of SET: a task set of the datasets, or a task file as `file:<path>`, such as one
/// task to measure again.
fn task_source(set: &str) -> Result<Box<dyn TaskSource>> {
    match set.strip_prefix("file:") {
        Some(path) if !path.is_empty() => Ok(Box::new(JsonlTasks::new(path))),
        Some(_) => Err(usage("give a path after file:")),
        None => Ok(Box::new(Datasets::new(&cache_dir(None)?).resolve(set)?)),
    }
}

fn usage(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Usage, message)
}

fn tool_error(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Tool, message)
}

/// What every project is made with.
struct Setup {
    nest: Vec<String>,
    config: Option<String>,
    root: PathBuf,
}

static SETUP: std::sync::OnceLock<Setup> = std::sync::OnceLock::new();
static OPENED: AtomicUsize = AtomicUsize::new(0);

fn run() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{HELP}\n{OPTIONS}");
        return Ok(());
    }
    if let Some(path) = take_option(&mut args, "--diagnose")? {
        let set = args.first().map(String::as_str).unwrap_or("core:smoke");
        let tasks = task_source(set)?.tasks()?;
        let mut judges = Judges::new(tasks, Repos::new(&cache_dir(None)?));
        judges.diagnose(Path::new(&path))?;
        return Ok(());
    }
    let again = match args.iter().position(|arg| arg == "--rejudge") {
        Some(index) => {
            args.remove(index);
            true
        }
        None => false,
    };
    if again {
        let set = args.first().cloned().unwrap_or_else(|| "core:smoke".into());
        let output = PathBuf::from(
            args.get(1)
                .cloned()
                .unwrap_or_else(|| "target/bench/pinpoint".into()),
        );
        let tasks = task_source(&set)?.tasks()?;
        let mut judges = Judges::new(tasks, Repos::new(&cache_dir(None)?));
        println!("{}", rejudge_folder(&output, &TOOLS, &mut judges)?);
        println!("Scored the results in {} again.", output.display());
        return Ok(());
    }
    let nest_only = args.iter().any(|a| a == "--nest-only");
    args.retain(|a| a != "--nest-only");
    let replay_from = take_option(&mut args, "--replay")?.map(PathBuf::from);
    let agent = match replay_from {
        Some(_) => None,
        None => Some(ChatAgent::from_args(&mut args)?),
    };
    let runs = match take_option(&mut args, "--runs")? {
        Some(runs) => runs
            .parse()
            .map_err(|_| usage(format!("--runs {runs}: not a number")))?,
        None => 1,
    };
    let config = take_option(&mut args, "--config")?
        .map(std::fs::read_to_string)
        .transpose()?;
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR"));
    let nest = take_option(&mut args, "--nest")?.map_or_else(
        || checkout.join("tools").join("rag").join("cli.mjs"),
        PathBuf::from,
    );
    let add = match args.iter().position(|arg| arg == "--add-core") {
        Some(index) => {
            args.remove(index);
            true
        }
        None => false,
    };
    let mut args = args.into_iter();
    let set = args.next().unwrap_or_else(|| "core:smoke".into());
    let output = PathBuf::from(
        args.next()
            .unwrap_or_else(|| "target/bench/pinpoint".into()),
    );
    if let Some(extra) = args.next() {
        return Err(usage(format!("unexpected {extra}; see --help")));
    }

    let nest = std::fs::canonicalize(&nest)
        .map_err(|error| usage(format!("{}: {error}", nest.display())))?;
    let nest = if nest.extension().is_some_and(|extension| extension == "mjs") {
        vec!["node".to_owned(), nest.to_string_lossy().into_owned()]
    } else {
        vec![nest.to_string_lossy().into_owned()]
    };
    let root = bench_root()?.join("pinpoint");
    std::fs::create_dir_all(&root)?;
    eprintln!("projects in {}", root.display());
    let _ = SETUP.set(Setup { nest, config, root });

    if let Some(from) = replay_from {
        let tasks = task_source(&set)?.tasks()?;
        let mut judges = Judges::new(tasks, Repos::new(&cache_dir(None)?));
        let markdown = replay::replay(
            &from,
            if nest_only { &TOOLS[1..2] } else { &TOOLS[1..] },
            &output,
            &mut judges,
            NestTool::open,
        )?;
        std::fs::create_dir_all(&output)?;
        std::fs::write(output.join("replay.md"), &markdown)?;
        println!("{markdown}");
        println!("Wrote the replay to {}.", output.display());
        return Ok(());
    }

    let datasets = Datasets::new(&cache_dir(None)?);
    if add {
        let installed = datasets.installed()?;
        for name in CORE {
            if !installed.contains_key(name) {
                let entry = catalog::find(name).expect("a task set of core");
                eprintln!("Adding {} ({}, {})", entry.name, entry.title, entry.license);
                datasets.add(entry, false)?;
            }
        }
    }

    let tasks = task_source(&set)?.tasks()?;
    let runner = Runner::new().boxed_source(task_source(&set)?);
    let runner = if nest_only {
        runner.tool_versioned("knowledge-nest", VERSION, NestTool::open)
    } else {
        runner
            .tool_versioned("file-search", FILE_SEARCH_VERSION, FileSearch::open)
            .tool_versioned("knowledge-nest", VERSION, NestTool::open)
            .tool_set(TOOLS[2], [TOOLS[0], TOOLS[1]])
    };
    let mut report = runner
        .agent(agent.expect("an agent unless replaying"))
        .runs(runs)
        .progress(true)
        .run()?;
    // The output of the Knowledge-Nest tools, read as the judge reads files (docs/eval.md 7.3).
    let mut judges = Judges::new(tasks, Repos::new(&cache_dir(None)?));
    let limit = report.limits.consumption;
    for tool in &mut report.tools {
        judges.rejudge_tool(tool, limit)?;
    }
    report.write(&output)?;
    println!("{}", report.markdown());
    println!("Wrote the results to {}.", output.display());
    Ok(())
}

/// The folder of the projects of the benchmarks: outside the checkout, kept between runs
/// (docs/eval.md, 7.4).
fn bench_root() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("KNOWLEDGE_NEST_BENCH_CACHE") {
        return Ok(PathBuf::from(dir));
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .ok_or_else(|| usage("set KNOWLEDGE_NEST_BENCH_CACHE to a folder for the projects"))?;
    Ok(base.join("knowledge-nest").join("bench"))
}

/// Runs a nest command in a project and returns its JSON.
fn nest(setup: &Setup, args: &[&str]) -> Result<Value> {
    let output = Command::new(&setup.nest[0])
        .args(&setup.nest[1..])
        .args(args)
        .arg("--json")
        // The user's global configuration is not read, so only the project's file counts.
        .env(
            "KNOWLEDGE_NEST_GLOBAL_CONFIG",
            setup.root.join("no-global-config.yaml"),
        )
        .stdin(Stdio::null())
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let value: Value = serde_json::from_str(text.trim()).map_err(|_| {
        tool_error(format!(
            "nest {}: {}{}",
            args.join(" "),
            text.trim(),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    })?;
    if !output.status.success() {
        return Err(tool_error(format!("nest {}: {value}", args.join(" "))));
    }
    Ok(value)
}

/// `nest serve` of a project built over the repository of a task, as an MCP client sees it.
struct NestTool {
    project: PathBuf,
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
}

impl NestTool {
    fn open(repo: &Path) -> Result<Self> {
        let setup = SETUP.get().expect("the setup is made before the run");
        let number = OPENED.fetch_add(1, Ordering::SeqCst);
        let project = setup
            .root
            .join(format!("{PROJECT_PREFIX}{}-{number}", std::process::id()));
        if project.exists() {
            remove_project(&project)?;
        }
        let project_arg = project.to_string_lossy().into_owned();
        let repo_arg = repo.to_string_lossy().into_owned();
        let started = (|| -> Result<Child> {
            nest(
                setup,
                &[
                    "init",
                    "mcp",
                    &project_arg,
                    "--source",
                    &repo_arg,
                    "--no-embedding",
                    "--no-ocr",
                    "--code",
                ],
            )?;
            // The configuration --code wrote, as it is: it reads the code files, skips the files
            // without text to index and excludes the outside code a repository holds.
            if let Some(config) = &setup.config {
                let repo = repo_arg.replace('\\', "/");
                let config_file = project.join("KnowledgeNestfile.yaml");
                std::fs::write(&config_file, config.replace("${REPO}", &repo))?;
            }
            nest(
                setup,
                &["build", "--project", &project_arg, "--skip-unsupported"],
            )?;
            Ok(Command::new(&setup.nest[0])
                .args(&setup.nest[1..])
                .args(["serve", "--project", &project_arg])
                .env(
                    "KNOWLEDGE_NEST_GLOBAL_CONFIG",
                    setup.root.join("no-global-config.yaml"),
                )
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?)
        })();
        // A project that did not start is removed here; one that did is removed on drop.
        let mut child = match started {
            Ok(child) => child,
            Err(error) => {
                let _ = remove_project(&project);
                return Err(error);
            }
        };
        let input = child.stdin.take().expect("piped");
        let output = BufReader::new(child.stdout.take().expect("piped"));
        let mut tool = Self {
            project,
            child,
            input,
            output,
            next: 0,
        };
        tool.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "knowledge-nest-pinpoint", "version": VERSION }
            }),
        )?;
        tool.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))?;
        Ok(tool)
    }

    fn send(&mut self, message: &Value) -> Result<()> {
        writeln!(self.input, "{message}")?;
        self.input.flush()?;
        Ok(())
    }

    /// Sends a request and waits for its answer, skipping notifications.
    fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next += 1;
        let id = self.next;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        loop {
            let mut line = String::new();
            if self.output.read_line(&mut line)? == 0 {
                return Err(tool_error(format!("nest serve ended during {method}")));
            }
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = message.get("error") {
                return Err(tool_error(format!("nest serve, {method}: {error}")));
            }
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

/// The name of a tool as the model sees it.
fn outward(name: &str) -> String {
    name.replace('.', "_")
}

impl McpTool for NestTool {
    fn tools(&mut self) -> Result<Vec<ToolDefinition>> {
        let listed = self.request("tools/list", json!({}))?;
        let names: Vec<String> = listed["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
            .collect();
        let renamed = |text: &str| {
            names.iter().fold(text.to_owned(), |text, name| {
                text.replace(name, &outward(name))
            })
        };
        Ok(listed["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|tool| ToolDefinition {
                name: outward(tool["name"].as_str().unwrap_or_default()),
                description: tool["description"].as_str().map(renamed),
                input_schema: tool["inputSchema"].clone(),
            })
            .collect())
    }

    fn call(&mut self, name: &str, arguments: &Value) -> Result<ToolOutput> {
        // Every tool of serve is `knowledge.<name>`; the model sees `knowledge_<name>`.
        let inward = match name.strip_prefix("knowledge_") {
            Some(tool) => format!("knowledge.{tool}"),
            None => name.to_owned(),
        };
        let result = self.request(
            "tools/call",
            json!({ "name": inward, "arguments": arguments }),
        )?;
        let text = result["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let mut text = text;
        for tool in ["read", "search", "tree", "grep", "explore"] {
            text = text.replace(&format!("knowledge.{tool}"), &format!("knowledge_{tool}"));
        }
        Ok(ToolOutput {
            text,
            error: result["isError"].as_bool().unwrap_or(false),
        })
    }
}

impl Drop for NestTool {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Err(error) = remove_project(&self.project) {
            eprintln!("  {}: {error}", self.project.display());
        }
    }
}

/// Removes the folder of a project this tool made.
fn remove_project(project: &Path) -> std::io::Result<()> {
    let ours = project
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(PROJECT_PREFIX));
    if ours && project.join("KnowledgeNestfile.yaml").exists() {
        std::fs::remove_dir_all(project)
    } else {
        Ok(())
    }
}
