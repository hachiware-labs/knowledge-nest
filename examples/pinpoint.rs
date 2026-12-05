//! Measures the search of Knowledge-Nest with pinpoint-bench (docs/eval.md, 7.3): how little
//! tool output an agent needs to find the code an issue must fix, compared task by task with the
//! file search an agent uses by default.
//!
//! The tool is the one `nest serve` gives an agent: for each task, a new project is made over the
//! checked-out repository, built with `nest build`, and served over MCP on standard input and
//! output. The tools are the ones serve lists, with their descriptions, as an agent sees them.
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

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use chat_agent::{ChatAgent, OPTIONS, take_option};
use pinpoint_bench::catalog::{self, CORE};
use pinpoint_bench::{
    Datasets, Error, ErrorKind, FILE_SEARCH_VERSION, FileSearch, McpTool, Result, Runner,
    ToolDefinition, ToolOutput, cache_dir,
};
use serde_json::{Value, json};

/// The version of this tool, for `run.json`. It changes with what the tool does around serve.
const VERSION: &str = "3";

/// The prefix of the folders of the projects, checked before one is removed.
const PROJECT_PREFIX: &str = "task-";

const HELP: &str = "\
usage: pinpoint [SET] [OUTPUT] [options]

  SET                          the task set (default: core:smoke)
  OUTPUT                       the folder of the results (default: target/bench/pinpoint)
  --runs N                     solves of each task (default: 1)
  --config FILE                a KnowledgeNestfile.yaml for the projects, in place of the one
                               `nest init mcp` writes; ${REPO} in it is the repository
  --nest FILE                  the nest CLI: a .mjs file run with node, or an executable
                               (default: tools/rag/cli.mjs of this checkout)
  --add-core                   install the task sets of core that are missing first";

fn main() -> std::process::ExitCode {
    chat_agent::exit(run())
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
    let agent = ChatAgent::from_args(&mut args)?;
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

    let report = Runner::new()
        .source(datasets.resolve(&set)?)
        // The first tool is what the others are compared with.
        .tool_versioned("file-search", FILE_SEARCH_VERSION, FileSearch::open)
        .tool_versioned("knowledge-nest", VERSION, NestTool::open)
        .tool_set(
            "file-search+knowledge-nest",
            ["file-search", "knowledge-nest"],
        )
        .agent(agent)
        .runs(runs)
        .progress(true)
        .run()?;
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

/// The largest source file the product loads (src/source_load.rs).
const LOAD_LIMIT: u64 = 1024 * 1024;

/// Code files that `loader.auto` does not claim. The project reads them as plain text through
/// `loader.command`, as `loader.code` is not implemented yet (docs/transform.md).
const CODE: &str = "c,h,cc,cpp,cxx,hpp,hh,hxx,m,mm,rb,php,kt,kts,swift,scala,sc,tcl,sh,bash,zsh,\
ps1,lua,pl,pm,r,dart,ex,exs,erl,hrl,hs,ml,mli,clj,cljs,zig,nim,groovy,gradle,svelte,vue,css,\
scss,less,html,xml,proto,cmake,ini,cfg,graphql,tf,el,vim,jl,fs,vb";

/// Files of the repository a build would stop at: over the load limit, not UTF-8, or without text
/// (a parser that returns no text stops the build). The walk skips what the scan skips (names
/// starting with a dot, `node_modules`, links).
fn unreadable(repo: &Path) -> Result<Vec<String>> {
    fn walk(root: &Path, directory: &Path, found: &mut Vec<String>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = entry.file_type()?;
            if name.starts_with('.') || name == "node_modules" || kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() {
                walk(root, &path, found)?;
            } else if kind.is_file() {
                let unreadable = entry.metadata()?.len() > LOAD_LIMIT
                    || !std::str::from_utf8(&std::fs::read(&path)?)
                        .is_ok_and(|text| !text.trim().is_empty());
                if unreadable {
                    let relative = path.strip_prefix(root).unwrap_or(&path);
                    found.push(
                        relative
                            .components()
                            .map(|part| part.as_os_str().to_string_lossy().into_owned())
                            .collect::<Vec<_>>()
                            .join("/"),
                    );
                }
            }
        }
        Ok(())
    }
    let mut found = Vec::new();
    walk(repo, repo, &mut found)?;
    found.sort();
    Ok(found)
}

/// The configuration `nest init mcp` wrote, with the unreadable files excluded and the code files
/// read as text.
fn adapt(config: &str, excluded: &[String]) -> Result<String> {
    let patterns = excluded
        .iter()
        // Glob characters in a name are escaped, so the pattern matches that file only.
        .map(|file| {
            let escaped: String = file
                .chars()
                .flat_map(|c| match c {
                    '*' | '?' | '[' | ']' | '{' | '}' | '(' | ')' => {
                        vec!['[', c, ']']
                    }
                    c => vec![c],
                })
                .collect();
            serde_json::to_string(&escaped).expect("a string")
        })
        .collect::<Vec<_>>()
        .join(", ");
    let reader = format!(
        "    - use: loader.command\n      with:\n        match: [\"**/*.{{{CODE}}}\"]\n        \
         command: [\"node\", \"-e\", \"process.stdin.pipe(process.stdout)\"]\n        \
         input: stdin\n        output: text\n        version: \"{VERSION}\"\n        env: {{}}\n        \
         timeout_ms: 120000\n        concurrency: 4\n    - use: loader.auto\n"
    );
    let mut adapted = config.to_owned();
    for (from, to) in [
        (
            "        exclude: []\n",
            format!("        exclude: [{patterns}]\n"),
        ),
        ("    - use: loader.auto\n", reader),
    ] {
        if !adapted.contains(from) {
            return Err(tool_error(format!(
                "the configuration of nest init mcp has no {:?}",
                from.trim()
            )));
        }
        adapted = adapted.replacen(from, &to, 1);
    }
    Ok(adapted)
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
                ],
            )?;
            let config_file = project.join("KnowledgeNestfile.yaml");
            if let Some(config) = &setup.config {
                let repo = repo_arg.replace('\\', "/");
                std::fs::write(&config_file, config.replace("${REPO}", &repo))?;
            } else {
                let config = std::fs::read_to_string(&config_file)?;
                std::fs::write(&config_file, adapt(&config, &unreadable(repo)?)?)?;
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
        let inward = match name {
            "knowledge_search" => "knowledge.search",
            "knowledge_read" => "knowledge.read",
            "knowledge_explore" => "knowledge.explore",
            other => other,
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
        Ok(ToolOutput {
            text: text
                .replace("knowledge.read", "knowledge_read")
                .replace("knowledge.search", "knowledge_search"),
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
