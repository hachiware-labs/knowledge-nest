//! Scores the runs again with a judge that reads the output of the Knowledge-Nest tools
//! (docs/eval.md, 7.3).
//!
//! pinpoint-bench takes the file of a line of a result from a header `==> path <==` or from the
//! line itself (`path:562:text`); other lines count only when their text is found nowhere else
//! in the repository. The output of `knowledge.grep`, `knowledge.read` and `knowledge.search`
//! names its files in its own way, so for judging only, the lines that name a file become
//! headers, and the numbered lines of `knowledge.grep` are a format the judge is given. A line
//! still reaches a gold line only when its text is that line, so nothing is reached that did not
//! arrive. The consumption is counted on the output as it was.

use std::collections::HashMap;
use std::fs;
use std::io::{BufReader, Write};
use std::path::Path;
use std::sync::LazyLock;

use pinpoint_bench::compare::{compare, read_results};
use pinpoint_bench::run::comparisons_markdown;
use pinpoint_bench::{
    Checkout, Counter, DirFiles, Event, Gold, Judge, O200k, Repos, Result, Task, TaskScore,
    ToolReport, Transcript, score_within,
};
use regex::Regex;

/// A matched or added line of `knowledge.grep`: `  L5  [impl Pump > fn check  #L4-7]  text`,
/// `  L4-  text`.
const GREP_LINE: &str =
    r"^\s+L(?P<line>[0-9]+)-?\s+(?:\[.*#L[0-9]+(?:-[0-9]+)?\]\s+)?(?P<text>.*)$";

/// A file of `knowledge.grep`: `docs:src/pump.rs`.
static GREP_FILE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([A-Za-z0-9_.@-]+:[^\s#]+)$").expect("a valid pattern"));
/// The first line of `knowledge.read`: `docs:src/pump.rs#L4-7 (8 lines in the document)`.
static READ_HEAD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([A-Za-z0-9_.@-]+:[^\s#]+)#L[0-9]+-[0-9]+ \(").expect("a valid pattern")
});
/// The line before a passage in the text of `knowledge.search`: `file:///C:/…/src/pump.rs:4`.
static SEARCH_PASSAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^file:///(.+):([0-9]+)$").expect("a valid pattern"));
/// A file of the places of `knowledge.search` in a code project: `docs:src/pump.rs (8 lines)`.
static SEARCH_FILE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([A-Za-z0-9_.@-]+:[^\s#]+) \([0-9,]+ lines?\)$").expect("a valid pattern")
});

/// The output of a call as the judge reads it, or `None` when it is read as it is.
fn judged_output(tool: &str, output: &str) -> Option<String> {
    let headers: &[&Regex] = if tool.ends_with("knowledge_grep") {
        &[&GREP_FILE]
    } else if tool.ends_with("knowledge_read") {
        &[&READ_HEAD]
    } else if tool.ends_with("knowledge_search") {
        &[&SEARCH_PASSAGE, &SEARCH_FILE]
    } else {
        return None;
    };
    let lines: Vec<String> = output
        .lines()
        .map(
            |line| match headers.iter().find_map(|header| header.captures(line)) {
                Some(found) if found.len() == 3 => {
                    format!("==> {}:{} <==", &found[1], &found[2])
                }
                Some(found) => format!("==> {} <==", &found[1]),
                None => line.to_owned(),
            },
        )
        .collect();
    Some(lines.join("\n"))
}

/// A counter that gives each judged output the size of the output it was made from.
struct AsWritten<'a> {
    inner: &'a dyn Counter,
    sizes: HashMap<String, usize>,
}

impl Counter for AsWritten<'_> {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn count(&self, text: &str) -> usize {
        self.sizes
            .get(text)
            .copied()
            .unwrap_or_else(|| self.inner.count(text))
    }
}

/// The judges of the tasks, each made once from a checkout of its repository.
pub struct Judges {
    tasks: HashMap<String, Task>,
    repos: Repos,
    judges: HashMap<String, Judge>,
}

impl Judges {
    pub fn new(tasks: Vec<Task>, repos: Repos) -> Self {
        Self {
            tasks: tasks
                .into_iter()
                .map(|task| (task.id.clone(), task))
                .collect(),
            repos,
            judges: HashMap::new(),
        }
    }

    fn task(&self, id: &str) -> Result<&Task> {
        self.tasks.get(id).ok_or_else(|| {
            pinpoint_bench::Error::new(
                pinpoint_bench::ErrorKind::Usage,
                format!("{id} is not a task of the set"),
            )
        })
    }

    /// A new checkout of the repository of a task.
    pub fn checkout(&self, id: &str) -> Result<Checkout> {
        let task = self.task(id)?;
        self.repos.checkout(&task.repository, &task.id)
    }

    fn judge(&mut self, id: &str) -> Result<(&Task, &Judge)> {
        let task = self.tasks.get(id).ok_or_else(|| {
            pinpoint_bench::Error::new(
                pinpoint_bench::ErrorKind::Usage,
                format!("{id} is not a task of the set"),
            )
        })?;
        if !self.judges.contains_key(id) {
            let checkout = self.repos.checkout(&task.repository, &task.id)?;
            let judge = Judge::new(Gold::of(task)?, &DirFiles::new(checkout.path()))?
                .with_format(GREP_LINE)?;
            self.judges.insert(id.to_owned(), judge);
        }
        Ok((task, &self.judges[id]))
    }

    /// Inspect recorded outputs only. A replay retains the old submission.
    pub fn diagnose(&mut self, path: &Path) -> Result<()> {
        let records = Transcript::read(BufReader::new(fs::File::open(path)?))?;
        for ((task, run), transcript) in Transcript::group(records) {
            let (spec, judge) = self.judge(&task)?;
            let mut shown = pinpoint_bench::judge::Received::default();
            let mut first = HashMap::new();
            let mut answer = None;
            for (i, record) in transcript.records.iter().enumerate() {
                match &record.event {
                    Event::Call {
                        tool,
                        arguments,
                        output,
                        ..
                    } => {
                        let text = judged_output(tool, output);
                        judge.receive_call(
                            tool,
                            arguments,
                            text.as_deref().unwrap_or(output),
                            &mut shown,
                        );
                        for (f, hunks) in judge.reached(&shown).hunks.iter().enumerate() {
                            for (h, reached) in hunks.iter().enumerate() {
                                if *reached {
                                    first.entry((f, h)).or_insert((i, tool));
                                }
                            }
                        }
                    }
                    Event::Submit {
                        locations,
                        accepted: true,
                        ..
                    } => {
                        answer = Some(locations.as_slice());
                        break;
                    }
                    _ => {}
                }
            }
            let reached = judge.reached(&shown);
            let hit = pinpoint_bench::hits(judge.gold(), answer.unwrap_or_default());
            for (f, file) in judge.gold().files.iter().enumerate() {
                for (h, lines) in file.hunks.iter().enumerate() {
                    let stage = match (reached.files[f], reached.hunks[f][h], hit.hunks[f][h]) {
                        (_, true, true) => "shown_hit",
                        (_, false, true) => "unseen_hit",
                        (_, true, false) => "answer_miss",
                        (false, _, false) => "file_miss",
                        _ => "range_miss",
                    };
                    println!(
                        "{}",
                        serde_json::json!({
                            "task": task, "run":run, "split":spec.split(), "file":file.path,
                            "hunk":h, "lines":lines, "first_record":first.get(&(f,h)),
                            "submitted":answer.is_some(), "stage":stage
                        })
                    );
                }
            }
        }
        Ok(())
    }

    /// Scores one run again, keeping what the runner set.
    pub fn rejudge(
        &mut self,
        score: &TaskScore,
        transcript: &Transcript,
        limit: usize,
    ) -> Result<TaskScore> {
        let (task, judge) = self.judge(&score.task)?;
        let counter = O200k;
        let mut judged = transcript.clone();
        let mut sizes = HashMap::new();
        for record in &mut judged.records {
            if let Event::Call { tool, output, .. } = &mut record.event
                && let Some(text) = judged_output(tool, output)
            {
                sizes.insert(text.clone(), counter.count(output));
                *output = text;
            }
        }
        let counter = AsWritten {
            inner: &counter,
            sizes,
        };
        let mut again = score_within(task, judge, &judged, &counter, Some(limit))?;
        again.open_ms = score.open_ms;
        again.budget = score.budget;
        if again.language.is_none() {
            again.language = score.language.clone();
        }
        Ok(again)
    }

    /// Scores the runs of a tool again, in place.
    pub fn rejudge_tool(&mut self, tool: &mut ToolReport, limit: usize) -> Result<()> {
        let scores = std::mem::take(&mut tool.scores);
        for (score, transcript) in scores.iter().zip(&tool.transcripts) {
            tool.scores.push(self.rejudge(score, transcript, limit)?);
        }
        Ok(())
    }
}

/// Scores the results in a folder again: the tools in order, the baseline first. Writes
/// `tasks.jsonl`, `summary.json` and `comparison.json` again, and returns the comparisons in
/// Markdown.
pub fn rejudge_folder(output: &Path, tools: &[&str], judges: &mut Judges) -> Result<String> {
    let mut reports: Vec<ToolReport> = Vec::new();
    for name in tools {
        let folder = output.join(name);
        let (conditions, mut tool) = read_results(&folder)?;
        let path = folder.join("transcripts.jsonl");
        let records = Transcript::read(BufReader::new(fs::File::open(&path)?))?;
        let mut transcripts: HashMap<(String, u32), Transcript> =
            Transcript::group(records).into_iter().collect();
        let limit = conditions.limits[1];
        let mut scores = Vec::new();
        for score in &tool.scores {
            let key = (score.task.clone(), score.run);
            let Some(transcript) = transcripts.remove(&key) else {
                scores.push(score.clone());
                continue;
            };
            let again = judges.rejudge(score, &transcript, limit)?;
            eprintln!(
                "{name} {} run {}: hunks reached {} -> {}",
                score.task, score.run, score.hunks_reached, again.hunks_reached
            );
            scores.push(again);
        }
        tool.scores = scores;
        let mut tasks = fs::File::create(folder.join("tasks.jsonl"))?;
        for score in &tool.scores {
            serde_json::to_writer(&mut tasks, score)?;
            tasks.write_all(b"\n")?;
        }
        let summary = serde_json::to_string_pretty(&tool.summary(&conditions.counter))?;
        fs::write(folder.join("summary.json"), summary + "\n")?;
        reports.push(tool);
    }
    let Some((baseline, others)) = reports.split_first() else {
        return Ok(String::new());
    };
    let comparisons: Vec<_> = others.iter().map(|tool| compare(baseline, tool)).collect();
    fs::write(
        output.join("comparison.json"),
        serde_json::to_string_pretty(&comparisons)? + "\n",
    )?;
    let mut out = String::from(
        "| tool | gold hunks hit | gold hunks reached | reached some gold line | o200k_base (median) |\n| --- | ---: | ---: | ---: | ---: |\n",
    );
    for tool in &reports {
        let summary = serde_json::to_value(tool.summary("o200k_base"))?;
        let all = &summary["groups"][0];
        let percent = |key: &str| {
            all[key]
                .as_f64()
                .map_or("-".to_owned(), |value| format!("{:.1}%", value * 100.0))
        };
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            tool.info.name,
            percent("hunk_hit_mean"),
            percent("hunk_recall_mean"),
            percent("reached_some_line"),
            all["consumption_median"]
        ));
    }
    out.push('\n');
    out.push_str(&comparisons_markdown(&comparisons, "o200k_base"));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_files_of_the_knowledge_nest_tools_as_headers() {
        let grep = "docs:src/pump.rs\n  L5  [impl Pump > fn check  #L4-7]  pub fn check\n1 match in 1 file.";
        assert_eq!(
            judged_output("knowledge_grep", grep).unwrap(),
            "==> docs:src/pump.rs <==\n  L5  [impl Pump > fn check  #L4-7]  pub fn check\n1 match in 1 file."
        );
        let read = "docs:src/pump.rs#L4-7 (8 lines in the document)\n4| /// Checks it.";
        assert_eq!(
            judged_output("knowledge-nest__knowledge_read", read).unwrap(),
            "==> docs:src/pump.rs <==\n4| /// Checks it."
        );
        let search = "1. docs:src/pump.rs#L4-7\n\nText of the best passages:\n\nsrc/pump.rs\nfile:///C:/repo/src/pump.rs:4\n/// Checks it.";
        assert!(
            judged_output("knowledge_search", search)
                .unwrap()
                .contains("\n==> C:/repo/src/pump.rs:4 <==\n/// Checks it.")
        );
        let places = "1 place for \"check\", best first.\ndocs:src/pump.rs (8 lines)\n  [1] impl Pump > pub fn check(&self) -> bool  #L4-7\n        5| pub fn check(&self) -> bool {";
        assert_eq!(
            judged_output("knowledge_search", places).unwrap(),
            "1 place for \"check\", best first.\n==> docs:src/pump.rs <==\n  [1] impl Pump > pub fn check(&self) -> bool  #L4-7\n        5| pub fn check(&self) -> bool {"
        );
        assert_eq!(judged_output("Grep", grep), None);
        let line = Regex::new(GREP_LINE).unwrap();
        let found = line
            .captures("  L5  [impl Pump > fn check  #L4-7]      pub fn check")
            .unwrap();
        assert_eq!(
            (&found["line"], found["text"].trim()),
            ("5", "pub fn check")
        );
        let added = line.captures("  L4-  /// Checks it.").unwrap();
        assert_eq!((&added["line"], &added["text"]), ("4", "/// Checks it."));
    }
}
