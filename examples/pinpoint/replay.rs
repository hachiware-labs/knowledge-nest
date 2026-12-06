//! Replays the calls of recorded runs on the tool as it is now, without a model (docs/code.md,
//! 8.1): each call of a Knowledge-Nest tool is sent again with the same arguments, and the runs,
//! with the new results, are scored as they were. It compares the answers to the same questions;
//! how an agent would go on from a new answer is measured by running the agent.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufReader, BufWriter, Write};
use std::path::Path;

use pinpoint_bench::compare::read_results;
use pinpoint_bench::{Counter, Event, McpTool, O200k, Result, TaskScore, Transcript};

use crate::rejudge::Judges;

/// Whether a tool is one of Knowledge-Nest, by the name the agent saw.
fn ours(tool: &str) -> bool {
    tool.starts_with("knowledge_") || tool.contains("__knowledge_")
}

/// The name of a tool as the tool itself takes it: without the name of the set.
fn own_name(tool: &str) -> &str {
    tool.rsplit("__").next().unwrap_or(tool)
}

/// What the calls of one tool of Knowledge-Nest gave, before and after.
#[derive(Default)]
struct Calls {
    calls: usize,
    before: usize,
    after: usize,
    errors_before: usize,
    errors_after: usize,
}

/// One run, before and after.
struct Run {
    set: String,
    task: String,
    before: TaskScore,
    after: TaskScore,
}

/// Replays the runs of `sets` in the results in `from`, writes their transcripts with the new
/// results under `output`, and returns the comparison in Markdown.
pub fn replay<T: McpTool>(
    from: &Path,
    sets: &[&str],
    output: &Path,
    judges: &mut Judges,
    mut open: impl FnMut(&Path) -> Result<T>,
) -> Result<String> {
    let counter = O200k;
    // The runs of each set, by task.
    let mut recorded: BTreeMap<String, Vec<(String, TaskScore, Transcript)>> = BTreeMap::new();
    let mut limits = HashMap::new();
    for set in sets {
        let folder = from.join(set);
        let (conditions, tool) = read_results(&folder)?;
        limits.insert(set.to_string(), conditions.limits[1]);
        let path = folder.join("transcripts.jsonl");
        let records = Transcript::read(BufReader::new(fs::File::open(&path)?))?;
        let mut transcripts: HashMap<(String, u32), Transcript> =
            Transcript::group(records).into_iter().collect();
        for score in tool.scores {
            if let Some(transcript) = transcripts.remove(&(score.task.clone(), score.run)) {
                recorded.entry(score.task.clone()).or_default().push((
                    set.to_string(),
                    score,
                    transcript,
                ));
            }
        }
    }

    let mut calls: BTreeMap<String, Calls> = BTreeMap::new();
    let mut runs: Vec<Run> = Vec::new();
    let mut written: BTreeMap<String, Vec<Transcript>> = BTreeMap::new();
    for (task, recorded) in recorded {
        let checkout = judges.checkout(&task)?;
        eprintln!("[replay] {task}: building the project");
        let mut tool = open(checkout.path())?;
        let definitions = tool.tools()?;
        for (set, score, transcript) in recorded {
            let mut again = transcript.clone();
            for record in &mut again.records {
                match &mut record.event {
                    Event::Definitions { tools } => {
                        tools.retain(|tool| !ours(&tool.name));
                        tools.extend(definitions.iter().cloned());
                    }
                    Event::Call {
                        tool: name,
                        arguments,
                        output,
                        error,
                        ..
                    } if ours(name) => {
                        let result = tool.call(own_name(name), arguments);
                        let (text, failed) = match result {
                            Ok(result) => (result.text, result.error),
                            Err(failure) => (failure.to_string(), true),
                        };
                        let entry = calls.entry(own_name(name).to_owned()).or_default();
                        entry.calls += 1;
                        entry.before += counter.count(output);
                        entry.after += counter.count(&text);
                        entry.errors_before += usize::from(*error);
                        entry.errors_after += usize::from(failed);
                        *output = text;
                        *error = failed;
                    }
                    _ => {}
                }
            }
            let limit = limits[&set];
            let before = judges.rejudge(&score, &transcript, limit)?;
            let after = judges.rejudge(&score, &again, limit)?;
            eprintln!(
                "[replay] {set} {task}: hunks reached {} -> {}, consumption {} -> {}",
                before.hunks_reached, after.hunks_reached, before.consumption, after.consumption
            );
            written.entry(set.clone()).or_default().push(again);
            runs.push(Run {
                set,
                task: task.clone(),
                before,
                after,
            });
        }
        drop(tool);
        drop(checkout);
    }

    for (set, transcripts) in &written {
        let folder = output.join(set);
        fs::create_dir_all(&folder)?;
        let mut file = BufWriter::new(fs::File::create(folder.join("transcripts.jsonl"))?);
        for transcript in transcripts {
            transcript.write(&mut file)?;
        }
        file.flush()?;
    }
    Ok(markdown(&calls, &runs))
}

fn markdown(calls: &BTreeMap<String, Calls>, runs: &[Run]) -> String {
    let mut out = String::from(
        "The calls of the Knowledge-Nest tools, replayed (o200k_base):\n\n| tool | calls | before | after | failed before | failed after |\n| --- | ---: | ---: | ---: | ---: | ---: |\n",
    );
    for (tool, calls) in calls {
        out.push_str(&format!(
            "| {tool} | {} | {} | {} | {} | {} |\n",
            calls.calls, calls.before, calls.after, calls.errors_before, calls.errors_after
        ));
    }
    out.push_str("\nThe runs, scored with the results before and after:\n\n| set | runs | reached every gold file | reached some gold line | gold hunks reached | consumption (median) | definitions |\n| --- | ---: | ---: | ---: | ---: | ---: | ---: |\n");
    let mut sets: Vec<&str> = Vec::new();
    for run in runs {
        if !sets.contains(&run.set.as_str()) {
            sets.push(&run.set);
        }
    }
    for set in sets {
        let of: Vec<&Run> = runs.iter().filter(|run| run.set == set).collect();
        let share = |value: &dyn Fn(&TaskScore) -> Option<bool>, after: bool| {
            let values: Vec<bool> = of
                .iter()
                .filter_map(|run| value(if after { &run.after } else { &run.before }))
                .collect();
            percent(values.iter().filter(|v| **v).count() as f64 / values.len().max(1) as f64)
        };
        let mean = |after: bool| {
            let values: Vec<f64> = of
                .iter()
                .filter_map(|run| (if after { &run.after } else { &run.before }).hunk_recall)
                .collect();
            percent(values.iter().sum::<f64>() / values.len().max(1) as f64)
        };
        let median = |after: bool| {
            let mut values: Vec<usize> = of
                .iter()
                .map(|run| (if after { &run.after } else { &run.before }).consumption)
                .collect();
            values.sort_unstable();
            match values.len() {
                0 => 0.0,
                n if n % 2 == 1 => values[n / 2] as f64,
                n => (values[n / 2 - 1] + values[n / 2]) as f64 / 2.0,
            }
        };
        out.push_str(&format!(
            "| {set} | {} | {} → {} | {} → {} | {} → {} | {} → {} | {} → {} |\n",
            of.len(),
            share(&|s| s.reached_file, false),
            share(&|s| s.reached_file, true),
            share(&|s| s.reached_some_line, false),
            share(&|s| s.reached_some_line, true),
            mean(false),
            mean(true),
            median(false),
            median(true),
            of.first()
                .map_or(0, |run| run.before.definitions_consumption),
            of.first()
                .map_or(0, |run| run.after.definitions_consumption),
        ));
    }
    out.push_str("\nBy task (gold hunks reached, consumption):\n\n");
    for run in runs {
        out.push_str(&format!(
            "- {} {}: {} → {}, {} → {}\n",
            run.set,
            run.task,
            run.before.hunks_reached,
            run.after.hunks_reached,
            run.before.consumption,
            run.after.consumption
        ));
    }
    out
}

fn percent(value: f64) -> String {
    format!("{:.1}%", value * 100.0)
}
